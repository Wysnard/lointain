//! The browser window: the tinted frame, the sidebar, and the page card the Chromium window
//! sits over.

use lointain_core::url;
use lointain_core::TabId;
use lointain_ui::button::IconButton;
use lointain_ui::labels::Dot;
use lointain_ui::folder_row::{FolderRow, PEEK_ICON, page_letter, peek_shown};
use lointain_ui::window_buttons::{self, WindowButtons};
use rune::{Color, Cursor, Cx, El, Tx, col, el, icon, row, spacer, text};

use crate::drag;
use crate::icons;
use crate::look::{Edges, Look};
use crate::state::{BarMode, State};

pub(crate) mod agent_row;
mod pins;
pub(crate) mod row_motion;
mod rows;
mod sidebar;

pub use pins::LIFTED_SIZE;
#[cfg(test)] pub(crate) use pins::{is_pulling_out, lifted_rect};
pub(crate) use pins::{PULL_OUT_MARGIN, can_drop_item_on_space, is_pulling_out_for, lifted_crosses_sidebar, lifted_in_peek_overlay, sidebar_edge};
use pins::lifted;
pub(crate) use sidebar::{sidebar_content, space_menu_open};
use sidebar::sidebar;

pub const PAGE: &str = "page";
/// About what macOS's dark glass looks like over a dim desktop, for pictures with no glass.
pub(crate) const DARK_FROST: &str = "#1C1C1E";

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
    } else if let Some(blend) = crate::space_swipe::blend(s) {
        Look::new(&s.theme, &blend)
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
        let page = crate::welcome::view(s, &l, win_w, win_h, reduced_transparency, reduced_motion).overlay_target(lointain_ui::behaviour::MENUS);
        return page.children(window_buttons(s, &l, cx));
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
    let mut root = row().w_full().h_full().overlay_target(lointain_ui::behaviour::MENUS);
    root = if glass > 0.0 {
        if rune::tooling::headless_run().is_some() {
            // Headless snaps have no AppKit glass view behind a transparent window; stand
            // in for macOS's glass frost, light or dark, so Air's translucent wash reads honestly.
            root.fill(crate::look::color(if l.dark { DARK_FROST } else { "#F5F5F3" }))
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
            el().w_full().h_full().fill(l.frame)
        } else if glass > 0.0 {
            el().w_full().h_full().fill(l.frame_at(glass))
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
        el().w(w * v).h_full().clip_rounded(0.0).child(sidebar(s, &l, win_h, reduced_motion).absolute(offset_x, 0.0).opacity(v.powf(2.0)))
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
    if s.nav_history.overlay_window.is_none()
        && let Some(rail) = crate::split::controls(s, &l, true, reduced_motion, reduced_transparency)
    {
        root = root.child(rail);
    }
    if (s.nav_history.overlay_window.is_none() || !s.nav_history.overlay_attached)
        && let Some(card) = crate::nav_history::panel(s, &l, (win_w, win_h), true)
    {
        root = root.child(card);
    }
    if s.site_info.is_some() || s.zoom_popover.is_some() || s.nav_history.is_open() || s.renaming.is_some() || s.creating_space.is_some() || (!s.sidebar && s.peek.is_visible()) {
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
                s.close_appearance_picker();
                s.close_site_info();
                s.close_zoom_popover_with_tx(tx);
                s.close_nav_history();
            }
        });
    }
    root.children(window_buttons(s, &l, cx))
}

/// The window's three buttons in full screen, where macOS takes its own away (the engine hides the
/// strip that would bring them back). On the way out they stay until macOS has its own in the
/// window again, which is when there is an inset to keep clear of.
fn window_buttons(s: &State, l: &Look, cx: &mut Cx<State>) -> Option<El> {
    let shown = s.full_screen_scene || cx.is_full_screen() || (s.full_screen.get() && cx.titlebar_inset() <= 0.0);
    s.full_screen.set(shown);
    shown.then(|| {
        let (x, y) = window_buttons::AT;
        WindowButtons::new(l, |_: &mut State, tx| tx.close_window(), |_, tx| tx.set_full_screen(false))
            .small(lointain_engine::small_window_buttons())
            .view()
            .key("window-buttons")
            .absolute(x, y)
    })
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
    // A click must not take the keys from the page.
    IconButton::new(l, glyph, label).disabled(!enabled).open(active).press(f).key(key).focusable(false)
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

    let space = (!s.b.in_private()).then(|| strip_space(s, l, win_w));
    let left_badge = if s.b.in_private() { crate::private::strip_badge(s, l) } else { crate::private::away_badge(s, l) };
    let has_private_badge = s.b.in_private() || s.b.private_space().is_some();

    let left_min = 76.0 + 85.0 + if s.b.in_private() { 220.0 } else if has_private_badge { 130.0 } else { 0.0 } + if s.b.in_private() { 0.0 } else { strip_space_w(s, win_w) };
    let right_min = 14.0 + 27.0 + if ext_count > 0 { ext_count as f32 * 30.0 + 4.0 } else { 0.0 };
    // The address stays in the middle of the window while there is room for it there.
    let right_min = if win_w - 2.0 * left_min >= 140.0 { right_min.max(left_min) } else { right_min };
    let symmetric = (!has_private_badge && win_w >= 560.0) || win_w >= 960.0;

    let mut left_group = row()
        .key("strip-left")
        .center_y()
        .child(el().w(76.0).shrink_by(0.0))
        .child(controls)
        .children(space)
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

/// The most room the Space's name gets in the strip.
fn strip_space_most(win_w: f32) -> f32 {
    (win_w * 0.16).clamp(96.0, 180.0)
}

/// About how much it takes, with the room around it.
fn strip_space_w(s: &State, win_w: f32) -> f32 {
    (s.b.current().name.chars().count() as f32 * 8.0 + 34.0).min(strip_space_most(win_w)) + 12.0
}

/// The Space on screen, in the strip: its dot and its name, which open its menu. It says whose
/// logins the page has, so it stays in a narrow window too.
fn strip_space(s: &State, l: &Look, win_w: f32) -> El {
    let sp = s.b.current();
    let open = space_menu_open(s);
    let mut b = row()
        .key(crate::tab_menu::STRIP_SPACE)
        .role("button")
        .label(format!("Space {}", sp.name))
        .expanded(open)
        .ml(4.0)
        .h(27.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .shrink_by(0.0)
        .max_w(strip_space_most(win_w))
        .radius(s.theme.radius.control)
        .hover_fill(l.wash(0.06))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut Tx| s.press_space_name(crate::tab_menu::STRIP_SPACE, None, tx))
        .on_secondary_press_local(|s: &mut State, p, tx| s.open_space_menu(s.b.active_space, p, crate::tab_menu::STRIP_SPACE.into(), tx))
        .child(Dot::new(l, l.space).view().shrink_by(0.0))
        .child(text(sp.name.clone()).font(l.font(12.0, 550.0)).color(l.ink.alpha(0.85)).truncate().min_w(0.0).shrink());
    if open {
        b = b.fill(l.wash(0.08));
    }
    b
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
    // What Lointain draws lies on the page's colour, a website on a plain sheet.
    let web = s.b.current().active.is_some_and(|t| !s.is_recovery_tab(t));
    let card = || {
        col()
            .key("card")
            .grow(1.0)
            .w_full()
            .radius(s.theme.radius.page)
            .fill(if web { l.sheet } else { l.page })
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
        // A web page alone on screen covers the card's place with no card behind it.
        if crate::page_without_card(s) {
            return col().key("card").grow(1.0).w_full();
        }
        // The empty card a page sits on: built again only when the look changes.
        return rune::memo("card", (l.fingerprint(), s.theme.radius.page.to_bits(), s.b.in_private()), card);
    }
    if s.b.in_private() {
        return crate::private::start(s, l, card(), window_w, window_h, card_h, reduced_motion);
    }
    crate::start::view(s, l, card(), window_w, card_h)
}

// Air Refined sidebar tokens (light mode only; dark / Private Night keeps its own tokens), shared
// with the site (`lointain_ui::sidebar`).
pub(crate) use lointain_ui::sidebar::{hover as sidebar_hover, icon_ink as sidebar_icon};

fn icon_button(l: &Look, glyph: &'static rune::Icon, label: &str, enabled: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    // A click must not take the keys from the page.
    IconButton::new(l, glyph, label).disabled(!enabled).press(f).focusable(false)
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

/// A page's icon, or a globe on the space colour when it gave none.
pub(crate) fn favicon(s: &State, l: &Look, id: TabId, size: f32) -> El {
    own_icon(s, l, id, size).unwrap_or_else(|| lointain_ui::tab_row::page_icon(l, &icons::GLOBE, page_colour(s, l, id), size))
}

/// The end of a closed folder's row: its first pages' icons, as many as leave the name its room in a
/// row `room` wide, and how many more there are. `None` for an open one, or one with no tab.
pub(crate) fn folder_peek(s: &State, l: &Look, f: &lointain_core::Folder, line: FolderRow, room: f32) -> Option<El> {
    let shown = peek_shown(&f.name, f.tabs.len(), room);
    let icon = |&id: &TabId| {
        own_icon(s, l, id, PEEK_ICON).unwrap_or_else(|| {
            let site = s.b.tab(id).and_then(|t| url::host(&t.url)).unwrap_or_default();
            page_letter(l, &site, page_colour(s, l, id), PEEK_ICON)
        })
    };
    line.peek(f.tabs[..shown].iter().map(icon), f.tabs.len() - shown)
}

/// What a closed folder holds, in words: "Dolomites, Alta Via 1 maps and 3 more".
pub(crate) fn folder_holds(s: &State, f: &lointain_core::Folder) -> String {
    let first: Vec<String> = f.tabs.iter().take(3).filter_map(|&id| s.b.tab(id)).map(|t| t.label()).collect();
    match (f.tabs.len() - first.len(), first.split_last()) {
        (0, Some((last, rest))) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        (0, _) => first.join(", "),
        (more, _) => format!("{} and {more} more", first.join(", ")),
    }
}

/// The colour a page with no icon stands on.
fn page_colour(s: &State, l: &Look, id: TabId) -> rune::Color {
    if s.b.is_private(id) {
        crate::private::mark(l)
    } else {
        s.b.tab(id).and_then(|t| s.b.space(t.space)).map_or(l.space, |sp| l.space_of(sp))
    }
}

/// The icon a page has of its own.
fn own_icon(s: &State, l: &Look, id: TabId, size: f32) -> Option<El> {
    if s.is_settings_tab(id) {
        let (bg, fg) = if l.dark { l.tile(l.space) } else { (crate::look::mix_oklab(l.surface, l.space, 0.24), crate::look::mix_oklab(l.space, l.ink, 0.48)) };
        return Some(row()
            .size(size, size)
            .center()
            .radius(size * 0.28)
            .fill(bg)
            .child(icon(&icons::SETTINGS, (size * 0.72).max(11.0)).color(fg)));
    }
    if let Some(t) = s.b.tab(id)
        && let Some(ext_id) = crate::extensions::extension_id_of_url(&t.url)
    {
        let name = s.extensions.iter().find(|e| e.id == ext_id).map(|e| e.name.as_str()).unwrap_or("Extension");
        return Some(crate::extensions::glyph(s, l, ext_id, name, size));
    }
    if s.is_history_tab(id) {
        let (bg, fg) = if l.dark { l.tile(l.space) } else { (crate::look::mix_oklab(l.surface, l.space, 0.24), crate::look::mix_oklab(l.space, l.ink, 0.48)) };
        return Some(row()
            .size(size, size)
            .center()
            .radius(size * 0.28)
            .fill(bg)
            .child(icon(&icons::HISTORY, (size * 0.72).max(11.0)).color(fg)));
    }
    if let Some(px) = s.icon(id) {
        return Some(el().size(size, size).radius(3.0).pixels(px));
    }
    let c = page_colour(s, l, id);
    let (bg, glyph) = if l.deep {
        l.no_icon()
    } else if l.dark {
        l.tile(c)
    } else {
        (crate::look::mix_oklab(l.surface, c, 0.30).alpha(0.88), crate::look::mix_oklab(c, l.ink, 0.58))
    };
    if s.b.tab(id).is_some_and(|t| url::is_pdf_url(&t.url)) {
        return Some(row()
            .size(size, size)
            .center()
            .radius(size * 0.28)
            .fill(bg)
            .child(icon(&icons::DOCUMENT, (size * 0.78).max(12.0)).color(glyph)));
    }
    let host = s.b.tab(id).and_then(|t| url::host(&t.url));
    let px = host.as_deref().and_then(icons::host_pixels)?;
    Some(icons::brand_el(px, size, (size * 0.22).max(3.0)))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drag::Spot;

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
        use crate::look::wcag::{blend, wcag_contrast as contrast};
        let theme = lointain_core::theme::Theme::default_theme();
        for hex in theme.spaces.iter().map(String::as_str).chain(["#000000", "#1B2A4A", "#F2A65A"]) {
            let l = Look::new(&theme, hex);
            let row_fg = blend(lointain_ui::sidebar::ink(&l), l.frame);
            assert!(contrast(row_fg, l.frame) >= 4.5, "{hex}: inactive tab label contrast < 4.5");
            let addr_bg = blend(Color::WHITE.alpha(0.68), l.frame);
            let addr_fg = blend(lointain_ui::sidebar::ink(&l), addr_bg);
            assert!(contrast(addr_fg, addr_bg) >= 4.5, "{hex}: address label contrast < 4.5");
            let active_bg = blend(lointain_ui::sidebar::active_fill(), l.frame);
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
            assert_eq!(find_btn[2], IconButton::SIDE, "{label}: find button width");
            assert_eq!(find_btn[3], IconButton::SIDE, "{label}: find button height");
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
