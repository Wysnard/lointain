//! The browser window: the tinted frame, the sidebar, and the page card the Chromium window
//! sits over.

use lointain_core::url;
use lointain_core::{FolderId, Section, SpaceId, TabId};
use rune::{Color, Cursor, Cx, El, Key, KeyEvent, Transition, Tx, col, el, icon, row, spacer, text, text_input};

use crate::drag::{self, DragItem, Spot};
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
    if let Some(preview) = crate::appearance::preview_colour(s) {
        Look::new(&s.theme, &preview)
    } else {
        Look::new(&s.theme, s.b.current().color(&s.theme))
    }
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    if s.bar_inline && s.quick_preview.is_some() && s.link_preview.is_none() {
        return crate::link_preview::quick_window_view(s, cx);
    }
    let l = look(s);
    cx.focus_ring(2.0, 2.0, l.accent);
    let reduced_transparency = cx.system_reduced_transparency();
    let reduced_motion = cx.system_reduced_motion();
    cx.reduced_motion(reduced_motion);
    s.peek.reduced_motion.set(reduced_motion);
    s.nav_history.win_size.set(cx.window_size());
    cx.help_look(crate::spaces_footer::help_look(&l, reduced_motion));
    if s.welcome.open {
        let (win_w, win_h) = cx.window_size();
        return crate::welcome::view(s, &l, win_w, win_h, reduced_transparency, reduced_motion);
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
    let (win_w, win_h) = cx.window_size();
    let on_right = sidebar_on_right(s);
    let sidebar_slot = (v > 0.001).then(|| {
        // The sidebar keeps its full width inside a clip that grows and shrinks, sliding
        // out toward its window edge, so nothing in it reflows while it moves.
        let w = s.theme.layout.sidebar_width;
        let offset_x = if on_right { w * (1.0 - v) } else { -w * (1.0 - v) };
        el().w(w * v).h_full().clip_rounded(0.0).child(sidebar(s, &l, reduced_transparency, win_h, reduced_motion).absolute(offset_x, 0.0).opacity(v.powf(2.0)))
    });
    // Hidden (or when the sidebar is on the right, leaving top-left for macOS traffic lights),
    // the page drops below the traffic lights and takes the outer gutter on its free edge.
    let top_pad = if on_right { 38.0 } else { lerp(38.0, g) };
    let card_h = (win_h - top_pad - g).max(0.0);
    let mut page_area = if on_right {
        col().w(0.0).min_w(0.0).grow(1.0).h_full().pt(top_pad).pb(g).pl(g).pr(lerp(g, 0.0))
    } else {
        col().w(0.0).min_w(0.0).grow(1.0).h_full().pt(top_pad).pb(g).pr(g).pl(lerp(g, 0.0))
    };
    if on_right && v >= 0.999 {
        // Keep the top-left titlebar area draggable while the sidebar sits on the right.
        root = root.child(row().key("right-drag-strip").absolute(0.0, 0.0).w_full().h(36.0).window_drag());
    }
    if v < 0.999 {
        root = root.child(collapsed_strip(s, &l, v, win_w));
    }
    let mut page_slot = page_card(s, &l, reduced_transparency, reduced_motion, win_w, win_h, card_h);
    let card_w = (win_w - s.theme.layout.sidebar_width * v - g - lerp(g, 0.0)).max(1.0);
    if let Some(lp) = crate::link_preview::inline_view(s, [0.0, 0.0, card_w as f64, card_h as f64], win_w as f64) {
        page_slot = el()
            .grow(1.0)
            .w_full()
            .h_full()
            .radius(s.theme.radius.page)
            .clip_rounded(s.theme.radius.page)
            .child(page_slot)
            .child(lp);
    }
    if let Some(pop) = crate::ext_manager::popup_panel(s, &l, card_w) {
        page_slot = el()
            .grow(1.0)
            .w_full()
            .h_full()
            .radius(s.theme.radius.page)
            .clip_rounded(s.theme.radius.page)
            .child(page_slot)
            .child(pop);
    }
    page_area = page_area.child(page_slot);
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
    if !s.sidebar && v <= 0.001 {
        root = root.child(crate::sidebar_peek::edge_view(s, win_w, win_h));
        if s.bar_inline && s.peek.is_visible() {
            root = root.child(crate::sidebar_peek::card_view(s, cx, true));
        }
    }
    // In headless runs (no live drag_window), draw the lifted card on root so snapshots and
    // replay tests see it; in the live app, `drag_overlay` draws it in a click-through child
    // window above the native CEF page windows. Only read `cx.active_app_drag()` while a drag is
    // active so idle frames never rebuild.
    if s.drag.is_some() {
        let live_at = cx.active_app_drag().and_then(|d| d.pointer());
        let not_allowed = s.drop_preview.is_none()
            && s.drag.is_some_and(|d| {
                d.tab_id().is_some_and(|tab| {
                    let d_live = drag::Drag { at: live_at.or(d.at), ..d };
                    is_pulling_out_for(s, d_live) && !crate::split::can_accept(s, tab)
                })
            });
        // Draw inline in headless mode (no drag_window) and until the click-through overlay window
        // is actually attached above CEF, so the floating card never flashes blank on handoff or
        // gets drawn twice.
        if (s.drag_window.is_none() || !s.drag_overlay_attached)
            && let Some(card) = lifted(s, &l, live_at, (win_w, win_h))
        {
            root = root.child(card);
        }
        root = root.cursor(if not_allowed { Cursor::NotAllowed } else { Cursor::Grabbing });
    }
    if (s.nav_history.overlay_window.is_none() || !s.nav_history.overlay_attached)
        && let Some(card) = crate::nav_history::panel(s, &l, (win_w, win_h), reduced_motion, true)
    {
        root = root.child(card);
    }
    if s.appearance_open || s.site_info.is_some() || s.zoom_popover.is_some() || s.nav_history.is_open() || s.renaming.is_some() || s.creating_space.is_some() || (!s.sidebar && s.peek.is_visible()) {
        root = root.on_background_press(|s: &mut State, tx: &mut Tx| {
            if s.renaming.is_some() {
                s.commit_space_rename_from_blur(tx);
            }
            if s.creating_space.is_some() {
                s.cancel_new_space(tx);
            }
            if !s.sidebar && s.peek.is_visible() {
                crate::sidebar_peek::dismiss(s, tx);
            } else {
                s.close_appearance();
                s.close_site_info();
                s.close_zoom_popover_with_tx(tx);
                s.close_nav_history();
            }
        });
    }
    root
}

/// The click-through overlay window's view (live app only): renders just the lifted tab card over
/// a transparent canvas above the native CEF page windows, driven by `s.drag.at` written by the
/// main window (this window ignores mouse events so its own `cx.active_app_drag()` has no pointer).
pub fn drag_overlay(s: &State, cx: &mut Cx<State>) -> El {
    let mut root = el().w_full().h_full();
    if s.drag_overlay_shown && s.drag.is_some() {
        let l = look(s);
        if let Some(card) = lifted(s, &l, None, cx.window_size()) {
            root = root.child(card);
        }
    }
    root
}

/// Compact 27×27 button used in the collapsed focused-mode top strip (matching Air Refined).
fn strip_button(
    l: &Look,
    key: &'static str,
    glyph: &'static rune::Icon,
    label: &'static str,
    enabled: bool,
    active: bool,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let rest = if !enabled {
        l.muted.alpha(0.42)
    } else if active {
        l.ink
    } else if l.dark {
        l.ink.alpha(0.84)
    } else {
        sidebar_icon(l)
    };
    let mut glyph_el = icon(glyph, 16.0).color(rest);
    if enabled && !l.dark {
        glyph_el = glyph_el.group_color(l.ink);
    }
    let mut b = row()
        .key(key)
        .size(27.0, 27.0)
        .center()
        .radius(6.0)
        .role("button")
        .label(label)
        .shrink_by(0.0)
        .child(glyph_el);
    if active {
        b = b.fill(if l.dark { l.wash(0.10) } else { l.ink.alpha(0.065) });
    }
    if enabled {
        b.hover_group()
            .hover_fill(if l.dark { l.wash(0.08) } else { sidebar_hover(l) })
            .cursor(Cursor::Pointer)
            .on_press(f)
    } else {
        b
    }
}

/// The 38pt focused-mode top strip shown while the sidebar is hidden: traffic-light clearance,
/// sidebar/back/forward controls and private status on the left, optically centered host + title
/// (with security cue) in the middle, and extension buttons + Find trigger on the right.
fn collapsed_strip(s: &State, l: &Look, v: f32, win_w: f32) -> El {
    let nav = s.b.current().active.and_then(|t| s.nav.get(&t)).copied().unwrap_or_default();
    let peeking = !s.sidebar && s.peek.is_visible();
    let sidebar_label = if peeking { "Pin sidebar" } else { "Show sidebar" };
    let mut sidebar_btn = strip_button(l, "strip-sidebar", &icons::SIDEBAR, sidebar_label, true, peeking, |s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx))
        .expanded(peeking)
        .on_hover_change(|s: &mut State, inside: bool, tx: &mut Tx| {
            crate::sidebar_peek::on_toggle_hover(s, inside, tx);
        });
    if !s.sidebar && v <= 0.001 {
        sidebar_btn = sidebar_btn.on_layout(|s: &mut State, r: [f32; 4]| {
            if s.peek.toggle_rect != Some(r) {
                s.peek.toggle_rect = Some(r);
            }
        });
    }
    let active = s.b.current().active;
    let controls = row()
        .gap(2.0)
        .center_y()
        .shrink_by(0.0)
        .child(sidebar_btn)
        .child(nav_strip_button(s, l, active, crate::nav_history::NavDirection::Back, nav.back))
        .child(nav_strip_button(s, l, active, crate::nav_history::NavDirection::Forward, nav.forward));

    let ext = crate::extensions::strip_buttons(s, l);
    let ext_count = ext.len();
    let can_find = s.b.current().active.is_some();
    let find_open = s.bar.open && s.bar.mode == BarMode::Find;
    let find_btn = strip_button(l, "strip-find", &icons::SEARCH, "Find in page", can_find, find_open, |s, tx| crate::find::toggle(s, tx));

    let left_badge = if s.b.in_private() { crate::private::strip_badge(s, l) } else { crate::private::away_badge(s, l) };
    let has_private_badge = s.b.in_private() || s.b.private_space().is_some();

    let left_min = 76.0 + 85.0 + if s.b.in_private() { 220.0 } else if has_private_badge { 130.0 } else { 0.0 };
    let right_min = 14.0 + 27.0 + if ext_count > 0 { ext_count as f32 * 30.0 + 4.0 } else { 0.0 };
    let symmetric = (!has_private_badge && win_w >= 560.0) || win_w >= 960.0;

    let mut left_group = row()
        .key("strip-left")
        .center_y()
        .child(el().w(76.0).shrink_by(0.0))
        .child(controls)
        .child(left_badge);
    let strip_zoom = crate::zoom::strip_badge(s, l);
    let mut right_group = row()
        .key("strip-right")
        .gap(4.0)
        .center_y();
    if let Some(zb) = strip_zoom {
        right_group = right_group.child(zb);
    }
    right_group = right_group
        .children(ext)
        .child(find_btn)
        .child(el().w(10.0).shrink_by(0.0));

    let middle = strip_middle(s, l, win_w);

    let mut strip = row()
        .key("collapsed-strip")
        .absolute(0.0, 0.0)
        .w_full()
        .h(38.0)
        .center_y()
        .window_drag()
        .opacity((1.0 - v).powf(2.0));

    if symmetric {
        left_group = left_group.w(0.0).min_w(left_min).grow(1.0);
        right_group = right_group.w(0.0).min_w(right_min).grow(1.0).justify_end();
        strip = strip.child(left_group).child(middle).child(right_group);
    } else {
        left_group = left_group.shrink_by(0.0);
        right_group = right_group.shrink_by(0.0);
        strip = strip.child(left_group).child(spacer()).child(middle).child(spacer()).child(right_group);
    }
    strip
}

/// The middle of the top strip while the sidebar is hidden: security cue, host, and page title.
/// On narrow windows (`<= 560pt`), the secondary title hides so the bold host stays legible.
/// Action feedback and errors float in the bottom-center toast pill regardless of sidebar state.
fn strip_middle(s: &State, l: &Look, win_w: f32) -> El {
    let Some(t) = s.b.active_tab() else {
        return row().key("strip-middle").min_w(0.0);
    };
    let shown = s.pending.get(&t.id).filter(|_| t.loading).unwrap_or(&t.url);
    let host = address_of(s, shown);
    let secure = s.secure.get(&t.id).copied().unwrap_or(false) && shown == &t.url;
    let web = shown.starts_with("http://") || shown.starts_with("https://");
    let not_secure = web && !t.loading && !secure && s.secure.contains_key(&t.id);
    let title = if t.title.is_empty() { String::new() } else { t.title.clone() };
    let show_title = win_w > 560.0 && !title.is_empty() && title != host;

    let mut r = row().key("strip-middle").px(10.0).gap(7.0).center_y().min_w(0.0).max_w(620.0).shrink();
    if secure {
        r = r.child(icon(&icons::LOCK, 12.0).color(l.muted).label("Secure connection").shrink_by(0.0));
    } else if not_secure {
        r = r.child(text("Not secure").font(l.font(11.0, 600.0)).color(l.danger_tone().ink).shrink_by(0.0));
    }
    let host_color = if l.dark { l.ink.alpha(0.92) } else { l.ink };
    let mut host_el = text(host).font(l.font(12.0, 600.0)).color(host_color).truncate();
    if show_title {
        host_el = host_el.shrink_by(0.0);
    } else {
        host_el = host_el.min_w(0.0).shrink();
    }
    r = r.child(host_el);
    if show_title {
        r = r.child(text(title).font(l.font(12.0, 450.0)).color(l.muted).truncate().min_w(0.0).shrink());
    }
    r
}

/// The card the page sits over, or a split's two (`split::cards` lays them out).
fn page_card(s: &State, l: &Look, reduced_transparency: bool, reduced_motion: bool, window_w: f32, window_h: f32, card_h: f32) -> El {
    crate::split::cards(s, l, single_card(s, l, reduced_transparency, reduced_motion, window_w, window_h, card_h), reduced_transparency, window_w, card_h)
}

fn single_card(s: &State, l: &Look, reduced_transparency: bool, reduced_motion: bool, window_w: f32, window_h: f32, card_h: f32) -> El {
    let g = s.theme.layout.gutter;
    let v = s.sidebar_shown.clamp(0.0, 1.0);
    let fallback_w = (window_w - s.theme.layout.sidebar_width * v - g - g * (1.0 - v)).max(0.0);
    let card_w = s.slot.map(|r| r[2]).unwrap_or(fallback_w);
    if s.settings_active() {
        return col()
            .grow(1.0)
            .w_full()
            .min_w(0.0)
            .h_full()
            .child(crate::settings::view(s, l, reduced_transparency, Some(card_w)));
    }
    if s.history_active() {
        return col()
            .grow(1.0)
            .w_full()
            .min_w(0.0)
            .h_full()
            .child(crate::history::view(s, l, Some(card_w), Some(card_h)));
    }
    if s.extensions_active() {
        return col()
            .grow(1.0)
            .w_full()
            .min_w(0.0)
            .h_full()
            .radius(s.theme.radius.page)
            .clip_rounded(s.theme.radius.page)
            .shade(if s.b.in_private() { Some(crate::private::page_glow(l)) } else { l.shadow_page })
            .edge(if s.b.in_private() { crate::private::page_edge(l) } else { l.border_page })
            .child(crate::ext_manager::view(s, l, card_w));
    }
    let card = || {
        col()
            .key("card")
            .grow(1.0)
            .w_full()
            .radius(s.theme.radius.page)
            .fill(l.page)
            .shade(if s.b.in_private() { Some(crate::private::page_glow(l)) } else { l.shadow_page })
            .edge(if s.b.in_private() { crate::private::page_edge(l) } else { l.border_page })
    };
    if let Some(id) = s.b.current().active {
        if s.is_recovery_tab(id) {
            let g = s.theme.layout.gutter;
            let fallback_w = (window_w - s.theme.layout.sidebar_width * s.sidebar_shown.clamp(0.0, 1.0) - g).max(0.0);
            let card_w = s.slot.map(|r| r[2]).unwrap_or(fallback_w);
            return card()
                .clip_rounded(s.theme.radius.page)
                .child(crate::recovery::view(s, l, id, Some(card_w), Some(card_h)));
        }
        // The empty card a page sits on: built again only when the look changes.
        return rune::memo("card", (l.fingerprint(), s.theme.radius.page.to_bits(), s.b.in_private()), card);
    }
    if s.b.in_private() {
        return crate::private::start(s, l, card(), window_w, window_h, card_h, reduced_motion);
    }
    crate::start::view(s, l, card(), window_w, card_h)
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

/// Air Refined sidebar tokens (light mode only; dark / Private Night keeps its own tokens).
fn sidebar_regular(l: &Look) -> rune::TextStyle {
    l.font(l.size, 400.0)
}

/// Opaque space-harmonized slate for inactive sidebar labels (~#343d49 on Personal Blue,
/// keeping >= 7:1 WCAG AAA contrast across every Space pastel tint in linear sRGB).
fn sidebar_ink(l: &Look) -> Color {
    crate::look::mix_oklab(l.ink, l.frame, 0.20)
}

/// Opaque space-harmonized slate for quiet sidebar icons at rest (~#404957 on Personal Blue).
pub(crate) fn sidebar_icon(l: &Look) -> Color {
    crate::look::mix_oklab(l.ink, l.frame, 0.28)
}

pub(crate) fn sidebar_hover(l: &Look) -> Color {
    l.ink.alpha(0.075)
}

fn sidebar_pin_fill(l: &Look) -> Color {
    l.ink.alpha(0.05)
}

pub(crate) fn sidebar_active_fill() -> Color {
    Color::WHITE.alpha(0.94)
}

fn icon_button(l: &Look, glyph: &'static rune::Icon, label: &str, enabled: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let rest = if enabled {
        if l.dark { l.ink.alpha(0.82) } else { sidebar_icon(l) }
    } else {
        l.muted.alpha(0.45)
    };
    let mut glyph_el = icon(glyph, 17.0).color(rest);
    if enabled && !l.dark {
        glyph_el = glyph_el.group_color(l.ink);
    }
    let b = row()
        .size(30.0, 28.0)
        .center()
        .radius(7.0)
        .role("button")
        .label(label.to_string())
        .child(glyph_el);
    if enabled {
        b.hover_group()
            .hover_fill(if l.dark { l.wash(0.08) } else { sidebar_hover(l) })
            .cursor(Cursor::Pointer)
            .on_press(f)
    } else {
        b
    }
}

fn nav_strip_button(s: &State, l: &Look, active: Option<TabId>, dir: crate::nav_history::NavDirection, enabled: bool) -> El {
    let glyph = match dir {
        crate::nav_history::NavDirection::Back => &icons::BACK,
        crate::nav_history::NavDirection::Forward => &icons::FORWARD,
    };
    let label = match dir {
        crate::nav_history::NavDirection::Back => "Back",
        crate::nav_history::NavDirection::Forward => "Forward",
    };
    let expanded = s.nav_history.is_expanded_for(active, dir);
    let mut b = strip_button(l, dir.button_key(true), glyph, label, enabled, expanded, move |s, tx| {
        crate::nav_history::on_arrow_click(s, dir, tx);
    })
    .aria_disabled(!enabled)
    .expanded(expanded)
    .controls("nav-history-popover")
    .focusable(enabled)
    .on_layout(move |s: &mut State, r: [f32; 4]| {
        if s.nav_history.button_rects[dir.idx()] != Some(r) {
            s.nav_history.button_rects[dir.idx()] = Some(r);
        }
    })
    .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
        crate::nav_history::on_arrow_hover(s, dir, inside, enabled, true, tx);
    });
    if enabled {
        b = b.press_on_return().on_key(move |s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx| {
            crate::nav_history::on_arrow_key(s, dir, enabled, true, ev, tx)
        });
    }
    b
}

fn nav_sidebar_button(s: &State, l: &Look, active: Option<TabId>, dir: crate::nav_history::NavDirection, enabled: bool, peeking: bool) -> El {
    let glyph = match dir {
        crate::nav_history::NavDirection::Back => &icons::BACK,
        crate::nav_history::NavDirection::Forward => &icons::FORWARD,
    };
    let label = match dir {
        crate::nav_history::NavDirection::Back => "Back",
        crate::nav_history::NavDirection::Forward => "Forward",
    };
    let expanded = s.nav_history.is_expanded_for(active, dir);
    let mut b = icon_button(l, glyph, label, enabled, move |s, tx| {
        crate::nav_history::on_arrow_click(s, dir, tx);
    })
    .key(dir.button_key(false))
    .aria_disabled(!enabled)
    .expanded(expanded)
    .controls("nav-history-popover")
    .focusable(enabled)
    .on_layout(move |s: &mut State, mut r: [f32; 4]| {
        if peeking && !s.bar_inline {
            let (ww, wh) = s.nav_history.win_size.get();
            let pr = crate::sidebar_peek::card_rect(ww, wh, s.theme.layout.sidebar_width, sidebar_on_right(s));
            r[0] += pr[0];
            r[1] += pr[1];
        }
        if s.nav_history.button_rects[dir.idx()] != Some(r) {
            s.nav_history.button_rects[dir.idx()] = Some(r);
        }
    })
    .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
        crate::nav_history::on_arrow_hover(s, dir, inside, enabled, false, tx);
    });
    if expanded {
        b = b.fill(if l.dark { l.wash(0.10) } else { l.ink.alpha(0.065) });
    }
    if enabled {
        b = b.press_on_return().on_key(move |s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx| {
            crate::nav_history::on_arrow_key(s, dir, enabled, false, ev, tx)
        });
    }
    b
}

fn sidebar(s: &State, l: &Look, reduced_transparency: bool, win_h: f32, reduced_motion: bool) -> El {
    sidebar_content(s, l, reduced_transparency, win_h, reduced_motion, false)
}

pub(crate) fn sidebar_content(s: &State, l: &Look, reduced_transparency: bool, win_h: f32, reduced_motion: bool, peeking: bool) -> El {
    let w = s.theme.layout.sidebar_width;
    let active = s.b.current().active;
    let nav = active.and_then(|t| s.nav.get(&t)).copied().unwrap_or_default();
    let loading = s.b.active_tab().is_some_and(|t| t.loading);

    // The top row, built again only when something it draws changed (`rune::memo`).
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
                .window_drag();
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
    let split_bar = crate::split::controls(s, l);
    let tray_el = crate::tab_selection::tray(s, l, reduced_motion);
    let ext_dock = ext_dock.filter(|_| ext_dock_fits(s, win_h, peeking, tray_el.is_some()));
    let has_ext_dock = ext_dock.is_some();
    let has_split_bar = split_bar.is_some();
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
        has_split_bar,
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
        .gap(10.0);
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
        if let Some(bar) = split_bar {
            upper = upper.child(drag::nowhere(s, bar));
        }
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
        c = c.child(upper);
    } else {
        c = c.child(header);
        // Always a child, empty for a space with no pins, so switching spaces keeps every row after
        // it in its place (a child coming and going made the old rows ghost over the new ones).
        if let Some(bar) = split_bar {
            c = c.child(drag::nowhere(s, bar));
        }
        c = c.child(pins.unwrap_or_else(el));
        if let Some(kept) = kept_el {
            if !sp.pinned.is_empty() {
                c = c.child(el().key("pins-divider").w_full().px(4.0).child(el().w_full().h(1.0).fill(l.line)));
            }
            c = c.child(kept);
        }
        c = c.child(divider).child(new_tab);
        if let Some(rf) = reg_folders_el {
            c = c.child(rf);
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
    c = c.child(frame.child(rest));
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
/// (multiple pin rows, split bar, kept tabs, folders) would otherwise overflow
/// or crowd out the compact card, `scroll_upper` wraps the upper workspace in a scrollable region
/// while capping downloads to the compact summary so content stays reachable without oscillation.
#[allow(clippy::too_many_arguments)]
fn sidebar_layout_plan(
    s: &State,
    win_h: f32,
    peeking: bool,
    has_ext_dock: bool,
    has_split_bar: bool,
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
    if has_split_bar {
        upper_min += s.theme.layout.row_height + gap;
    }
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
    row()
        .w_full()
        .h(22.0)
        .pl(6.0)
        .pr(3.0)
        .gap(5.0)
        .center_y()
        .on_secondary_press_local(|s: &mut State, p, tx| s.open_space_header_menu(p, "space-name".into(), tx))
        .child(dot)
        .child(name_btn)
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
    if s.is_history_tab(id) {
        let bg = if l.dark { l.space.alpha(0.24) } else { crate::look::mix_oklab(l.surface, l.space, 0.24) };
        let fg = if l.dark { l.space } else { crate::look::mix_oklab(l.space, l.ink, 0.48) };
        return row()
            .size(size, size)
            .center()
            .radius(size * 0.28)
            .fill(bg)
            .child(icon(&icons::HISTORY, (size * 0.72).max(11.0)).color(fg));
    }
    if s.is_extensions_tab(id) {
        let bg = if l.dark { l.space.alpha(0.24) } else { crate::look::mix_oklab(l.surface, l.space, 0.24) };
        let fg = if l.dark { l.space } else { crate::look::mix_oklab(l.space, l.ink, 0.48) };
        return row()
            .size(size, size)
            .center()
            .radius(size * 0.28)
            .fill(bg)
            .child(icon(&icons::PUZZLE, (size * 0.72).max(11.0)).color(fg));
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
    address_cow(s, u).into_owned()
}

/// [`address_of`], borrowed where it can be.
pub(crate) fn address_cow<'a>(s: &'a State, u: &'a str) -> std::borrow::Cow<'a, str> {
    use std::borrow::Cow;
    if let Some(rest) = u.strip_prefix("chrome-extension://") {
        let id = rest.split('/').next().unwrap_or("");
        return Cow::Borrowed(s.extensions.iter().find(|e| e.id == id).map(|e| e.name.as_str()).unwrap_or("Extension"));
    }
    if url::is_file(u) {
        return url::decode_file_name(u).map(Cow::Owned).unwrap_or_else(|| Cow::Borrowed(u.trim_end_matches('/')));
    }
    if u.starts_with("chrome://") || u.starts_with("lointain://") || u.starts_with("about:") {
        return Cow::Borrowed(u.trim_end_matches('/'));
    }
    Cow::Borrowed(url::host_str(u).unwrap_or_else(|| url::display_str(u)))
}

/// A split's two tabs as one row, like the pair on screen: left (or top) page first, each half
/// its own tab (click to give it the keys, drag it out, close it). The half with the keys is lit.
fn split_row(s: &State, l: &Look, sp: lointain_core::Split, active: Option<TabId>, is_first: bool) -> El {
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
            .label(f.name.clone())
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
                    .child(icon(&icons::FOLDER, 15.0).color(icon_c).shrink_by(0.0))
                    .child(text(f.name.clone()).font(l.font(l.size, 550.0)).color(ink).truncate().grow(1.0)),
            );

        if (hovered || chosen || (focused && is_open)) && !dragging {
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
            let guide_color = if l.dark { Color::WHITE.alpha(0.12) } else { l.line };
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
fn kept_tab_row(s: &State, l: &Look, look_key: u64, id: TabId, active: bool, is_first: bool, nested: bool) -> El {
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

/// The closed hand while a tab is held, over anything in the sidebar; `normal` otherwise.
fn hand(s: &State, normal: Cursor) -> Cursor {
    if s.drag.is_some() { Cursor::Grabbing } else { normal }
}

/// Speaker toggle colour: neutral ink on Air (`#353539`-equivalent), lavender on Private Night.
fn audio_ink(s: &State, l: &Look) -> Color {
    if s.b.in_private() {
        crate::private::mark_ink(l)
    } else if l.dark {
        l.ink.alpha(0.88)
    } else {
        crate::look::mix_oklab(l.ink, l.frame, 0.14)
    }
}

/// Rounded speaker button (`22×22` in 34pt rows, favicon-slot in pins/split halves) that mutes or
/// unmutes `id` in one click without selecting or dragging the tab, with accessible label, tooltip,
/// and hover-preview suppression.
fn audio_button(
    s: &State,
    l: &Look,
    id: TabId,
    ind: crate::audio::Indicator,
    btn_size: f32,
    icon_size: f32,
    key: String,
) -> El {
    let glyph = match ind {
        crate::audio::Indicator::Playing => &icons::VOLUME_HIGH,
        crate::audio::Indicator::Muted { .. } => &icons::VOLUME_MUTED,
    };
    let lbl = s.audio.button_label(s, id);
    let fg = audio_ink(s, l);
    let mut glyph_el = icon(glyph, icon_size).color(fg);
    if !l.dark && !s.b.in_private() {
        glyph_el = glyph_el.group_color(l.ink);
    }
    row()
        .key(key)
        .size(btn_size, btn_size)
        .center()
        .radius(6.0)
        .role("button")
        .label(lbl.clone())
        .help(lbl)
        .focusable(true)
        .press_on_return()
        .hover_group()
        .hover_fill(if l.dark { l.wash(0.10) } else { sidebar_hover(l) })
        .cursor(hand(s, Cursor::Pointer))
        .shrink_by(0.0)
        .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
            crate::hover_preview::on_audio_hover(s, id, inside, tx);
        })
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.hover_preview.dismiss_hard();
            s.toggle_tab_mute(id);
            tx.instant();
        })
        .child(glyph_el)
}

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
fn landing(s: &State, pinned: bool) -> Option<usize> {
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
fn insert_line_color(s: &State, l: &Look) -> Color {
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
fn pin_slot_style(s: &State, l: &Look, over: bool) -> (Color, Color) {
    if s.b.in_private() {
        let m = crate::private::mark(l);
        (m.alpha(if over { 0.12 } else { 0.06 }), m.alpha(if over { 0.72 } else { 0.45 }))
    } else if l.dark {
        (l.ink.alpha(if over { 0.08 } else { 0.04 }), l.muted.alpha(if over { 0.75 } else { 0.50 }))
    } else {
        (l.ink.alpha(if over { 0.045 } else { 0.025 }), l.ink.alpha(if over { 0.50 } else { 0.34 }))
    }
}

/// The open row-height slot where a dragged tab will land in today's list: transparent room so
/// neighbouring rows part cleanly, with a thin 2pt horizontal insertion line and a 6pt circular
/// leading dot on the left (no box fill, no border, no visible text).
fn row_slot(s: &State, l: &Look, is_first: bool) -> El {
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

/// While a tab is dragged in a space with nothing pinned, a subtle dashed pin slot (no visible
/// overlay text, retaining its accessible name). It sits over the hidden space-title band so
/// nothing in the list shifts under the pointer when the drag begins.
fn pin_zone(s: &State, l: &Look) -> Option<El> {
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
fn space_dot_near_item(s: &State, item: drag::DragItem, wx: f32, wy: f32) -> Option<SpaceId> {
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
fn lifted(s: &State, l: &Look, live_at: Option<[f32; 2]>, win_size: (f32, f32)) -> Option<El> {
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

fn spaces_bar(s: &State, l: &Look, reduced_motion: bool, dock_above: bool) -> El {
    crate::spaces_footer::view(s, l, reduced_motion, dock_above)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifted_badge_tracks_pointer_and_centers_above_space_dot() {
        let mut s = State::demo();
        let tab = s.b.current().tabs[0];
        let work = s.b.spaces[1].id;
        // Free tracking inside the sidebar and across its right edge (30×30 badge centered on pointer).
        let free = drag::Drag { item: drag::DragItem::Tab(tab), tab, over: None, last: None, at: Some([240.0, 220.0]), grab: [60.0, 17.0] };
        let r = lifted_rect(&s, free, None).unwrap();
        assert_eq!(r, [225.0, 205.0, LIFTED_SIZE, LIFTED_SIZE]);
        // Clamped inside the window's left edge.
        let at_left = drag::Drag { at: Some([2.0, 220.0]), ..free };
        assert_eq!(lifted_rect(&s, at_left, None).unwrap()[0], 4.0);
        // Normal rightward drift inside the sidebar stays in reorder mode; pull-out activates near edge.
        let drifted = drag::Drag { over: Some(Spot::Gap { pinned: false, gap: 0 }), at: Some([190.0, 220.0]), ..free };
        assert!(!is_pulling_out(drifted, 252.0));
        let at_edge = drag::Drag { at: Some([244.0, 220.0]), ..drifted };
        assert!(is_pulling_out(at_edge, 252.0));
        // Over a Space dot: centered horizontally on the dot, 6pt cleanly above it (inline == overlay).
        s.space_dot_rects.insert(work, [46.0, 820.0, 28.0, 28.0]);
        let over_space = drag::Drag { item: drag::DragItem::Tab(tab), tab, over: Some(Spot::Space(work)), last: None, at: Some([60.0, 834.0]), grab: [0.0, 0.0] };
        let inline_r = lifted_rect(&s, over_space, over_space.at).unwrap();
        let overlay_r = lifted_rect(&s, over_space, None).unwrap();
        assert_eq!(inline_r, overlay_r, "inline and live overlay positioning must match");
        assert_eq!(inline_r, [45.0, 784.0, LIFTED_SIZE, LIFTED_SIZE]);
        assert!(inline_r[1] + inline_r[3] <= 820.0 - 6.0, "floating favicon clears the Space dot");
    }

    #[test]
    fn lifted_crosses_sidebar_activates_overlay_before_cef_clip() {
        let mut s = State::demo();
        let tab = s.b.current().tabs[0];
        let work = s.b.spaces[1].id;
        // Centered vertical reorder: 30×30 badge spans [111..141], strictly inside 252pt sidebar.
        let vertical = drag::Drag { item: drag::DragItem::Tab(tab), tab, over: Some(Spot::Gap { pinned: false, gap: 0 }), last: None, at: Some([126.0, 220.0]), grab: [116.0, 17.0] };
        assert!(!lifted_crosses_sidebar(&s, vertical));
        // Over a Space dot: never activates the full-window overlay.
        let over_space = drag::Drag { over: Some(Spot::Space(work)), at: Some([60.0, 834.0]), ..vertical };
        assert!(!lifted_crosses_sidebar(&s, over_space));
        // Near the left sidebar's right edge (x=238 -> [223..253] > 250): activates before CEF clips.
        let near_edge = drag::Drag { at: Some([238.0, 220.0]), ..vertical };
        assert!(lifted_crosses_sidebar(&s, near_edge));
        // Right sidebar (edge at 1320 - 252 = 1068): centered inside is false, crossing left is true.
        s.config.sidebar.side = "right".into();
        let right_mid = drag::Drag { at: Some([1194.0, 220.0]), ..vertical };
        assert!(!lifted_crosses_sidebar(&s, right_mid));
        let right_edge = drag::Drag { at: Some([1082.0, 220.0]), ..vertical };
        assert!(lifted_crosses_sidebar(&s, right_edge));
    }

    #[test]
    fn air_refined_sidebar_geometry_and_alignment() {
        use rune::{Env, Runtime};
        let s = State::demo();
        let mut rt = Runtime::new(s, view, crate::WINDOW, Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        let rect = |key: &str| {
            let (r, _) = rt.presented(key).unwrap_or_else(|| panic!("missing element {key}"));
            r
        };
        let sb = rect("sidebar");
        assert_eq!(sb[2], 252.0, "sidebar width must stay 252pt");
        let addr = rect("address");
        assert_eq!(addr[0], 10.0);
        assert_eq!(addr[2], 232.0);
        assert_eq!(addr[3], 36.0, "address field height must stay 36pt");
        let nt = rect("new-tab");
        assert_eq!(nt[0], 10.0);
        assert_eq!(nt[2], 232.0);
        assert_eq!(nt[3], 34.0, "new-tab row height must stay 34pt");
        let active_tab = rt.state.b.current().active.unwrap();
        let tab = rect(&format!("tab-{}", active_tab.0));
        assert_eq!(tab[0], 10.0);
        assert_eq!(tab[2], 232.0);
        assert_eq!(tab[3], 34.0, "tab row height must stay 34pt");
        // Pinned tiles span 10..242 symmetrically, matching address and tab rows edge-to-edge.
        let pins = &rt.state.b.current().pinned;
        let first_pin = rect(&format!("pin-{}", pins[0].0));
        let last_pin = rect(&format!("pin-{}", pins[pins.len() - 1].0));
        assert_eq!(first_pin[0], 10.0);
        assert_eq!(first_pin[3], 42.0);
        assert!((last_pin[0] + last_pin[2] - 242.0).abs() < 0.5, "last pin right edge {} != 242", last_pin[0] + last_pin[2]);
        // Divider stays within the sidebar content width with symmetric 4pt inset.
        let div = rect("divider");
        assert_eq!(div[0], 10.0);
        assert_eq!(div[2], 232.0);
    }

    #[test]
    fn air_refined_sidebar_tokens_keep_wcag_aa_contrast_across_spaces() {
        let blend = |fg: Color, bg: Color| Color {
            r: fg.r * fg.a + bg.r * (1.0 - fg.a),
            g: fg.g * fg.a + bg.g * (1.0 - fg.a),
            b: fg.b * fg.a + bg.b * (1.0 - fg.a),
            a: 1.0,
        };
        let contrast = |a: Color, b: Color| {
            let (hi, lo) = if a.luminance() > b.luminance() {
                (a.luminance(), b.luminance())
            } else {
                (b.luminance(), a.luminance())
            };
            (hi + 0.05) / (lo + 0.05)
        };
        let theme = lointain_core::theme::Theme::default_theme();
        for hex in theme.spaces.iter().map(String::as_str).chain(["#000000", "#1B2A4A", "#F2A65A"]) {
            let l = Look::new(&theme, hex);
            let row_fg = blend(sidebar_ink(&l), l.frame);
            assert!(contrast(row_fg, l.frame) >= 4.5, "{hex}: inactive tab label contrast < 4.5");
            let addr_bg = blend(Color::WHITE.alpha(0.68), l.frame);
            let addr_fg = blend(sidebar_ink(&l), addr_bg);
            assert!(contrast(addr_fg, addr_bg) >= 4.5, "{hex}: address label contrast < 4.5");
            let active_bg = blend(sidebar_active_fill(), l.frame);
            assert!(contrast(l.ink, active_bg) >= 7.0, "{hex}: active tab label contrast < 7.0");
        }
    }

    #[test]
    fn collapsed_strip_desktop_small_narrow_and_private_layout() {
        use rune::{Env, Runtime};

        let make_state = |private: bool| {
            let mut s = State::demo();
            if private {
                let (p, _) = s.b.open_private("Private");
                let id = s.b.new_tab(p, "https://www.bankofexample.com/login").unwrap();
                s.b.tab_mut(id).unwrap().title = "Sign in — Bank of Example".into();
                s.b.tab_mut(id).unwrap().loading = false;
                s.b.select_tab(id).unwrap();
            }
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../defaults/extensions/lointain-hello");
            s.extensions = crate::extensions::read(&[dir]);
            s.sidebar = false;
            s.sidebar_shown = 0.0;
            if let Some(id) = s.b.current().active {
                s.secure.insert(id, true);
                s.nav.insert(id, crate::state::Nav { back: true, forward: true });
            }
            s
        };

        for (label, private, size, expect_centered, expect_title) in [
            ("desktop-air", false, (1320.0, 860.0), true, true),
            ("small-air", false, (720.0, 480.0), true, true),
            ("narrow-air", false, (500.0, 600.0), false, false),
            ("desktop-private", true, (1320.0, 860.0), true, true),
            ("small-private", true, (720.0, 480.0), false, true),
        ] {
            let mut rt = Runtime::new(make_state(private), view, size, Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0);
            let rect = |key: &str| {
                rt.presented(key).unwrap_or_else(|| panic!("{label}: missing {key}")).0
            };
            let strip = rect("collapsed-strip");
            assert_eq!(strip[3], 38.0, "{label}: strip height must be 38pt");
            let left = rect("strip-left");
            let mid = rect("strip-middle");
            let right = rect("strip-right");
            let find_btn = rect("strip-find");
            assert!(left[0] + left[2] <= mid[0] + 0.5, "{label}: left {left:?} overlaps middle {mid:?}");
            assert!(mid[0] + mid[2] <= right[0] + 0.5, "{label}: middle {mid:?} overlaps right {right:?}");
            assert!(find_btn[0] + find_btn[2] <= size.0 - 13.0, "{label}: find button {find_btn:?} clipped");
            assert_eq!(find_btn[2], 27.0, "{label}: find button width");
            assert_eq!(find_btn[3], 27.0, "{label}: find button height");
            if expect_centered {
                let mid_center = mid[0] + mid[2] / 2.0;
                assert!((mid_center - size.0 / 2.0).abs() < 2.0, "{label}: strip-middle center {mid_center} != {}", size.0 / 2.0);
            }
            let els = rt.elements();
            for (k, lbl) in [("strip-sidebar", "Show sidebar"), ("strip-back", "Back"), ("strip-forward", "Forward"), ("strip-find", "Find in page")] {
                let e = els.iter().find(|e| e.key.as_deref() == Some(k)).unwrap_or_else(|| panic!("{label}: missing {k}"));
                assert_eq!(e.role, "button");
                assert_eq!(e.label.as_deref(), Some(lbl));
            }
            assert!(els.iter().any(|e| e.label.as_deref() == Some("Secure connection")), "{label}: missing security lock");
            let active_title = rt.state.b.active_tab().unwrap().title.clone();
            let has_title = els.iter().any(|e| e.text.as_deref() == Some(active_title.as_str()));
            assert_eq!(has_title, expect_title, "{label}: title visibility mismatch (got {has_title})");
            if private {
                assert!(rt.presented("private-strip").is_some(), "{label}: private strip badge missing");
            }
        }
    }
}
