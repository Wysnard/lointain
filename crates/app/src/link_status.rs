//! Subtle page-corner hovered link destination pill (approved `01 Page corner` in
//! `target/link-status-review/destination.html`).
//!
//! Displays the real hovered link target reported by Chromium (`DisplayHandler::on_status_message`
//! -> `Event::LinkStatus`) in a compact, click-through pill 12pt inset from the bottom-left corner
//! of the relevant page or split pane. When the pointer would overlap the bottom-left pill, it
//! moves cleanly to the opposite corner (12pt inset from bottom-right).
//!
//! Separate from the clickable Link Preview feature (`crate::link_preview`): never navigates,
//! fetches, steals focus, intercepts pointer/keyboard events, or triggers idle polling/redraws.

use lointain_core::TabId;
use lointain_core::link_status::{FormattedLink, format_link_url};
use lointain_engine::seam::Host;
use rune::{Color, Cx, El, Transition, col, el, row, text};

use crate::look::{Look, color};
use crate::split::{self, Layout};
use crate::state::State;
use crate::view::look;

/// Element keys for headless tree & accessibility verification.
pub const LAYER_KEY: &str = "link-status-layer";
pub const PILL_KEY: &str = "link-status-pill";
pub const HOST_KEY: &str = "link-status-host";
pub const REST_KEY: &str = "link-status-rest";

/// Inset from the bottom and side edge of the relevant page or split pane (`12pt`).
pub const INSET: f32 = 12.0;
/// Pill corner radius (`8pt`, matching `01 Page corner`).
pub const RADIUS: f32 = 8.0;
/// Horizontal padding inside the pill (`10pt`).
pub const PAD_X: f32 = 10.0;
/// Vertical padding inside the pill (`7pt`).
pub const PAD_Y: f32 = 7.0;
/// Text size (`12pt`).
pub const FONT_SIZE: f32 = 12.0;
/// Maximum pill width on wide viewports so ultra-long URLs stay compact and subtle.
pub const MAX_DESKTOP_W: f32 = 560.0;
/// Approximate pill height (`12pt` text + `14pt` vertical padding + line leading) for dodge-zone math.
pub const PILL_H: f32 = 28.0;
/// Extra clearance around the bottom-left pill when checking whether the pointer would overlap it.
pub const DODGE_MARGIN: f32 = 12.0;

/// Currently displayed hovered link status for one visible web pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveStatus {
    pub tab: TabId,
    pub raw_url: String,
    pub formatted: FormattedLink,
    /// `true` when the pointer would overlap the bottom-left pill, placing it at bottom-right.
    pub dodge_right: bool,
}

/// Complete link-status state held on [`State`].
#[derive(Default)]
pub struct LinkStatus {
    pub active: Option<ActiveStatus>,
    /// Native click-through overlay window handle (live app only).
    pub window: Option<rune::WindowHandle>,
    pub excluded: bool,
    pub overlay_shown: bool,
    pub overlay_attached: bool,
    /// Last `Host::StatusDodgeZone` sent to the engine (avoids idle host calls).
    pub dodge_zone_sent: Option<(lointain_engine::TabKey, [f64; 4])>,
}

impl LinkStatus {
    pub fn is_visible(&self) -> bool {
        self.active.is_some()
    }

    pub fn active(&self) -> Option<&ActiveStatus> {
        self.active.as_ref()
    }

    /// Immediately clears any displayed link status. Returns `true` if one was visible.
    pub fn clear(&mut self) -> bool {
        self.active.take().is_some()
    }

    /// Clears the displayed link status if it belongs to `tab`. Returns `true` if cleared.
    pub fn clear_tab(&mut self, tab: TabId) -> bool {
        if self.active.as_ref().is_some_and(|a| a.tab == tab) {
            self.active = None;
            true
        } else {
            false
        }
    }

    /// Directly sets a hovered link status for deterministic headless scenes and tests.
    pub fn set_demo(&mut self, tab: TabId, raw_url: impl Into<String>, dodge_right: bool) {
        let raw_url = raw_url.into();
        if let Some(formatted) = format_link_url(&raw_url) {
            self.active = Some(ActiveStatus { tab, raw_url, formatted, dodge_right });
        } else {
            self.active = None;
        }
    }
}

/// Global suppression gate: the hover URL readout is hidden whenever a modal, command bar,
/// link preview, context menu, popover, drag, sidebar hover preview, or peeking sidebar is active,
/// or when Lointain is not the active app.
pub fn can_show(s: &State) -> bool {
    !s.welcome.open
        && !s.bar.open
        && s.link_preview.is_none()
        && s.tab_menu.is_none()
        && s.drag.is_none()
        && !s.divider_held
        && !s.appearance_open
        && s.site_info.is_none()
        && s.zoom_popover.is_none()
        && !s.nav_history.is_visible()
        && s.popover.is_none()
        && s.folder_editor.is_none()
        && s.renaming.is_none()
        && !s.hover_preview.is_visible()
        && !(!s.sidebar && s.peek.is_visible())
        && s.engine.app_active()
}

/// True when `tab` is a visible web pane in the active space and privacy context (not native,
/// not recovery, not in another space, not across the private boundary).
pub fn is_visible_web_pane(s: &State, tab: TabId) -> bool {
    if !s.b.current().contains(tab) || s.b.is_private(tab) != s.b.in_private() {
        return false;
    }
    if s.is_native_tab(tab) || s.is_recovery_tab(tab) {
        return false;
    }
    match split::layout(s) {
        Layout::Single => s.b.current().active == Some(tab),
        Layout::Pair(sp) => sp.has(tab),
        Layout::Preview { .. } | Layout::Replace { .. } => false,
    }
}

/// Resolves the window-space rect `[x, y, w, h]` of the page card or split pane belonging to `tab`.
/// Returns `None` if `tab` is not currently a visible web pane.
pub fn pane_rect_for(s: &State, tab: TabId, card: [f32; 4]) -> Option<[f32; 4]> {
    if !is_visible_web_pane(s, tab) {
        return None;
    }
    match split::layout(s) {
        Layout::Single => Some(card),
        Layout::Pair(sp) => {
            let (ra, rb) = split::panes(card, sp.axis, s.theme.layout.gutter, sp.share);
            if tab == sp.a {
                Some(ra)
            } else if tab == sp.b {
                Some(rb)
            } else {
                None
            }
        }
        Layout::Preview { .. } | Layout::Replace { .. } => None,
    }
}

/// Computes the maximum allowed pill width inside a pane of width `pane_w`, preserving `12pt`
/// clearance on both sides and capping width on wide desktop viewports.
pub fn pill_max_width(pane_w: f32) -> f32 {
    (pane_w - INSET * 2.0).clamp(0.0, MAX_DESKTOP_W)
}

/// Computes the bottom-left pointer-overlap dodge rect `[x, y, w, h]` in browser-window top-left
/// content coordinates for `pane` and `formatted`.
pub fn dodge_zone_for_pane(pane: [f32; 4], formatted: &FormattedLink) -> [f64; 4] {
    let [px, py, pw, ph] = pane;
    let max_w = pill_max_width(pw);
    let chars = formatted.host.chars().count() + formatted.rest.chars().count();
    let est_w = ((chars as f32 * 6.8) + PAD_X * 2.0).clamp(72.0_f32.min(max_w), max_w);
    let zone_w = (INSET + est_w + DODGE_MARGIN).min(pw * 0.65).max(0.0);
    let zone_h = (INSET + PILL_H + DODGE_MARGIN).min(ph * 0.5).max(0.0);
    [
        px as f64,
        (py + ph - zone_h).max(py) as f64,
        zone_w as f64,
        zone_h as f64,
    ]
}

fn point_in_rect(pt: [f32; 2], r: [f64; 4]) -> bool {
    let x = pt[0] as f64;
    let y = pt[1] as f64;
    x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]
}

/// Handles `Event::LinkStatus` from Chromium. Returns `true` only when visible UI state changed.
pub fn on_status(s: &mut State, tab: TabId, raw_url: String, pointer: Option<[f32; 2]>) -> bool {
    if raw_url.trim().is_empty() {
        return s.link_status.clear_tab(tab);
    }
    if !can_show(s) {
        return s.link_status.clear();
    }
    if !is_visible_web_pane(s, tab) {
        return false;
    }
    let Some(formatted) = format_link_url(&raw_url) else {
        return s.link_status.clear_tab(tab);
    };
    let dodge_right = if let Some(pt) = pointer
        && let Some(card) = current_card_rect(s)
        && let Some(pane) = pane_rect_for(s, tab, card)
    {
        point_in_rect(pt, dodge_zone_for_pane(pane, &formatted))
    } else if let Some(cur) = s.link_status.active()
        && cur.tab == tab
    {
        cur.dodge_right
    } else {
        false
    };

    if let Some(cur) = s.link_status.active()
        && cur.tab == tab
        && cur.raw_url == raw_url
        && cur.dodge_right == dodge_right
    {
        return false;
    }

    s.link_status.active = Some(ActiveStatus { tab, raw_url, formatted, dodge_right });
    true
}

/// Handles `Event::LinkStatusDodge` when the pointer crosses into or out of the bottom-left
/// overlap zone while a status pill is visible for `tab`.
pub fn on_dodge(s: &mut State, tab: TabId, dodge: bool) -> bool {
    let Some(cur) = s.link_status.active.as_mut() else {
        return false;
    };
    if cur.tab != tab || cur.dodge_right == dodge {
        return false;
    }
    cur.dodge_right = dodge;
    true
}

/// Reconciles active link status against current visibility and overlay gates. Zero work when idle.
/// Returns `true` if a stale or suppressed status was cleared.
pub fn reconcile(s: &mut State) -> bool {
    let Some(tab) = s.link_status.active.as_ref().map(|a| a.tab) else {
        return false;
    };
    if !can_show(s) || !is_visible_web_pane(s, tab) {
        s.link_status.active = None;
        return true;
    }
    false
}

/// Computes the current browser card rect from `s.slot` or window size fallback.
fn current_card_rect(s: &State) -> Option<[f32; 4]> {
    if let Some(slot) = s.slot {
        return Some(crate::card_rect(s, slot));
    }
    None
}

/// Updates the live click-through status overlay window and bottom-left dodge zone via the engine
/// host seam. Sends zero host calls on idle frames.
pub fn place_overlay(s: &mut State) {
    let active_pane = s.link_status.active.as_ref().and_then(|a| {
        if !can_show(s) {
            return None;
        }
        let card = current_card_rect(s)?;
        let pane = pane_rect_for(s, a.tab, card)?;
        Some((a.tab, pane, dodge_zone_for_pane(pane, &a.formatted)))
    });

    let want_zone = active_pane.map(|(tab, _, z)| (tab.0, z));
    if want_zone != s.link_status.dodge_zone_sent {
        s.link_status.dodge_zone_sent = want_zone;
        s.engine.host(Host::StatusDodgeZone(want_zone));
    }

    let want_overlay = active_pane.is_some() && !s.bar_inline;
    if want_overlay != s.link_status.overlay_shown {
        s.link_status.overlay_shown = want_overlay;
        s.link_status.overlay_attached = false;
        if let Some(w) = &s.link_status.window {
            let called = crate::overlay::show_status(s.engine.as_mut(), w, want_overlay); // sweep: allow, needs the link-status overlay window, which a headless run has none of
            s.link_status.overlay_attached = want_overlay && called;
        }
    } else if s.link_status.overlay_shown
        && !s.link_status.overlay_attached
        && let Some(w) = &s.link_status.window
        && let Some(n) = w.window_number()
    {
        s.engine.host(Host::ExcludeFromParent(n)); // sweep: allow, needs the link-status overlay window, which a headless run has none of
        s.engine.host(Host::StatusOverlay(n, true)); // sweep: allow, needs the link-status overlay window, which a headless run has none of
        s.link_status.overlay_attached = true;
    }
}

#[derive(Clone, Copy)]
struct Palette {
    bg: Color,
    border: Color,
    shadow: (f32, f32, Color),
    host_ink: Color,
    rest_ink: Color,
}

fn palette(l: &Look, private: bool) -> Palette {
    if private && l.dark {
        // Private Night equivalent: deep obsidian-violet raised pill with subtle lavender rim.
        Palette {
            bg: color("#1E1B2B").alpha(0.96),
            border: color("#B8A6FF").alpha(0.18),
            shadow: (2.0, 10.0, color("#050408").alpha(0.45)),
            host_ink: color("#ECE8F6"),
            rest_ink: color("#B9B2CF"),
        }
    } else if l.dark {
        Palette {
            bg: l.surface.alpha(0.96),
            border: l.line,
            shadow: (2.0, 10.0, Color::BLACK.alpha(0.40)),
            host_ink: l.ink,
            rest_ink: l.muted,
        }
    } else {
        // Approved 01 Page corner (`destination.html` `#status`): pale surface, fine rim, soft shadow.
        Palette {
            bg: color("#FCFCFB").alpha(0.98),
            border: Color::BLACK.alpha(0.06),
            shadow: (2.0, 9.0, color("#142135").alpha(0.095)),
            host_ink: color("#242426"),
            rest_ink: color("#66666C"),
        }
    }
}

/// Builds the positioned click-through status pill element for `s`, or `None` when nothing should
/// show. Uses exact pane flex alignment so the pill always lands 12pt inset from bottom-left (or
/// bottom-right when dodging the pointer) without width-guessing drift.
fn pill_in_pane(s: &State, win_size: (f32, f32)) -> Option<El> {
    let active = s.link_status.active.as_ref()?;
    if !can_show(s) {
        return None;
    }
    let card = s.slot.map(|r| crate::card_rect(s, r)).unwrap_or_else(|| {
        let g = s.theme.layout.gutter;
        let v = s.sidebar_shown.clamp(0.0, 1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * v;
        let on_right = crate::view::sidebar_on_right(s);
        let (win_w, win_h) = win_size;
        if on_right {
            let right_pad = s.theme.layout.sidebar_width * v + lerp(g, 0.0);
            [g, 38.0, (win_w - g - right_pad).max(1.0), (win_h - 38.0 - g).max(1.0)]
        } else {
            let x = s.theme.layout.sidebar_width * v + lerp(g, 0.0);
            let y = lerp(38.0, g);
            [x, y, (win_w - x - g).max(1.0), (win_h - y - g).max(1.0)]
        }
    });
    let pane = pane_rect_for(s, active.tab, card)?;
    let max_w = pill_max_width(pane[2]);
    if max_w < 36.0 || pane[3] < PILL_H + INSET * 2.0 {
        return None;
    }

    let l = look(s);
    let p = palette(&l, s.b.in_private());
    let inner_max = (max_w - PAD_X * 2.0).max(16.0);
    let host_max = if active.formatted.rest.is_empty() {
        inner_max
    } else {
        (inner_max * 0.68).max(inner_max.min(180.0))
    };

    let host_el = text(active.formatted.host.clone())
        .key(HOST_KEY)
        .font(l.font(FONT_SIZE, 550.0))
        .color(p.host_ink)
        .truncate()
        .max_w(host_max)
        .shrink_by(0.0);

    let mut pill = row()
        .key(PILL_KEY)
        .center_y()
        .px(PAD_X)
        .py(PAD_Y)
        .max_w(max_w)
        .radius(RADIUS)
        .fill(p.bg)
        .border(1.0, p.border)
        .shadow(p.shadow.0, p.shadow.1, p.shadow.2)
        .role("status")
        .label(active.formatted.full_text())
        .inert()
        .transition(Transition::none())
        .child(host_el);

    if !active.formatted.rest.is_empty() {
        pill = pill.child(
            text(active.formatted.rest.clone())
                .key(REST_KEY)
                .font(l.font(FONT_SIZE, 450.0))
                .color(p.rest_ink)
                .truncate()
                .min_w(0.0)
                .shrink(),
        );
    }

    let mut align_row = row().w_full().inert().transition(Transition::none()).child(pill);
    if active.dodge_right {
        align_row = align_row.justify_end();
    }

    let pane_box = col()
        .key(LAYER_KEY)
        .absolute(pane[0], pane[1])
        .w(pane[2])
        .h(pane[3])
        .px(INSET)
        .py(INSET)
        .justify_end()
        .inert()
        .instant_changes()
        .transition(Transition::none())
        .child(align_row);

    Some(pane_box)
}

/// Inline link-status layer for headless snapshots and tests (`s.bar_inline`).
pub fn inline_layer(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let pill = pill_in_pane(s, cx.window_size())?;
    Some(el().w_full().h_full().inert().child(pill))
}

/// Click-through overlay window view (live app only): renders just the status pill over a
/// transparent canvas above native Chromium page windows without stealing focus or mouse events.
pub fn overlay_view(s: &State, cx: &mut Cx<State>) -> El {
    let mut root = el().w_full().h_full().inert();
    if s.link_status.overlay_shown
        && let Some(pill) = pill_in_pane(s, cx.window_size())
    {
        root = root.child(pill);
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wcag_contrast(a: Color, b: Color) -> f32 {
        let la = a.luminance();
        let lb = b.luminance();
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    fn blend(fg: Color, bg: Color) -> Color {
        Color {
            r: fg.r * fg.a + bg.r * (1.0 - fg.a),
            g: fg.g * fg.a + bg.g * (1.0 - fg.a),
            b: fg.b * fg.a + bg.b * (1.0 - fg.a),
            a: 1.0,
        }
    }

    #[test]
    fn palettes_meet_wcag_aa_in_air_and_private_night() {
        let air = lointain_core::theme::Theme::default_theme();
        let night = crate::private::night(&air);
        for (name, theme, private, page_bg) in [
            ("air", &air, false, Color::WHITE),
            ("private-night", &night, true, color("#12101A")),
        ] {
            let l = Look::new(theme, theme.space_color(0));
            let p = palette(&l, private);
            let surf = blend(p.bg, page_bg);
            let host_cr = wcag_contrast(p.host_ink, surf);
            let rest_cr = wcag_contrast(p.rest_ink, surf);
            assert!(host_cr >= 7.0, "{name}: host ink contrast {host_cr:.2} < 7.0");
            assert!(rest_cr >= 4.5, "{name}: muted path contrast {rest_cr:.2} < 4.5");
        }
    }

    #[test]
    fn pill_max_width_and_dodge_zone_stay_in_pane_bounds() {
        assert_eq!(pill_max_width(1020.0), MAX_DESKTOP_W);
        assert_eq!(pill_max_width(400.0), 400.0 - INSET * 2.0);
        assert_eq!(pill_max_width(10.0), 0.0);

        let pane = [252.0, 8.0, 460.0, 464.0];
        let fmt = format_link_url("https://www.valgardena.it/en/hiking/seceda-ridge-trail/").unwrap();
        let z = dodge_zone_for_pane(pane, &fmt);
        assert!(z[0] >= pane[0] as f64);
        assert!(z[1] >= pane[1] as f64);
        assert!(z[0] + z[2] <= (pane[0] + pane[2]) as f64 + 0.01);
        assert!(z[1] + z[3] <= (pane[1] + pane[3]) as f64 + 0.01);
        // Bottom-left pointer is inside dodge zone; bottom-right pointer is outside.
        assert!(point_in_rect([270.0, 455.0], z));
        assert!(!point_in_rect([690.0, 455.0], z));
    }
}
