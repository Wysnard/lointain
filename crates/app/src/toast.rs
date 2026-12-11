//! Bottom-center floating monochrome toast pill, modeled on Lointain's Beacon app icon palette
//! (`scripts/icon.swift`: `#F4F4F1` off-white, `#16161B` / `#111115` obsidian, `#54545E` slate,
//! `12%` hairline rim, and `#F06449` coral-ember exclusively for the failure alert icon).
//!
//! Live runs draw the pill in a tight, non-activating child `NSWindow` (`overlay::TOAST_KEY`) so
//! it floats above Chromium's page window without stealing keyboard focus or blocking clicks and
//! scroll gestures outside the pill. Headless runs (`s.bar_inline`) draw the identical pill inline
//! at the same bottom-center position over the page card.

use lointain_core::toast::ToastKind;
use rune::{Color, Cursor, Cx, El, Transition, Tx, col, el, icon, row, text};

use crate::icons;
use crate::look::{Edges, Look, color};
use crate::state::State;

/// Vertical inset from the bottom edge of the page card to the bottom edge of the pill.
pub const BOTTOM_INSET: f32 = 20.0;
/// Maximum width of the toast pill before wrapping long error messages.
pub const PILL_MAX_W: f32 = 540.0;
/// Default pill size before its first layout pass reports exact bounds.
pub const DEFAULT_PILL: [f32; 2] = [320.0, 40.0];
/// Extra transparent padding around the pill inside the overlay window so its drop shadow is never
/// clipped by the window edge.
pub const SHADOW_PAD_X: f32 = 36.0;
pub const SHADOW_PAD_TOP: f32 = 20.0;
pub const SHADOW_PAD_BOTTOM: f32 = 38.0;

/// Monochrome Beacon tokens for the toast pill.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: Color,
    pub border: Color,
    pub ink: Color,
    pub muted: Color,
    pub btn_fill: Color,
    pub btn_hover: Color,
    pub error_icon: Color,
    pub shadow: (f32, f32, Color),
}

/// Whether the toast pill should render in dark obsidian mode, following Private Night or
/// `[pages] scheme` (`"light"`, `"dark"`, `"theme"`, or `"system"`).
pub fn is_dark(s: &State) -> bool {
    if s.b.in_private() && crate::private::is_night(s) {
        return true;
    }
    match s.config.pages.scheme.to_ascii_lowercase().as_str() {
        "dark" => true,
        "light" => false,
        "theme" => s.theme.dark(),
        _ => s.engine.system_dark(),
    }
}

/// Beacon icon palette for light or dark mode.
pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: color("#16161B").alpha(0.94),
            border: color("#FFFFFF").alpha(0.13),
            ink: color("#F4F4F1"),
            muted: color("#9A9AA6"),
            btn_fill: color("#F4F4F1").alpha(0.11),
            btn_hover: color("#F4F4F1").alpha(0.18),
            error_icon: color("#F06449"),
            shadow: (12.0, 32.0, color("#000000").alpha(0.56)),
        }
    } else {
        Palette {
            bg: color("#F4F4F1").alpha(0.95),
            border: color("#111115").alpha(0.13),
            ink: color("#111115"),
            muted: color("#54545E"),
            btn_fill: color("#111115").alpha(0.08),
            btn_hover: color("#111115").alpha(0.14),
            // Coral-ember deepened slightly on light off-white for >= 4.5:1 WCAG AA contrast.
            error_icon: color("#C83E24"),
            shadow: (10.0, 28.0, color("#0D0D10").alpha(0.14)),
        }
    }
}

/// Computes the tight overlay window rect (top-left content-view coordinates) centered horizontally
/// over `card` with its pill resting [`BOTTOM_INSET`] pt above `card`'s bottom edge.
pub fn overlay_rect(card: [f32; 4], pill_size: [f32; 2]) -> [f64; 4] {
    let [cx, cy, cw, ch] = card;
    let pw = pill_size[0].clamp(120.0, PILL_MAX_W);
    let ph = pill_size[1].clamp(36.0, 160.0);
    let win_w = pw + SHADOW_PAD_X * 2.0;
    let win_h = ph + SHADOW_PAD_TOP + SHADOW_PAD_BOTTOM;
    let x = cx + (cw - win_w) * 0.5;
    let y = cy + ch - BOTTOM_INSET - ph - SHADOW_PAD_TOP;
    [x.max(0.0) as f64, y.max(0.0) as f64, win_w as f64, win_h as f64]
}

/// The toast pill element itself, shared by both the live overlay window and headless inline layer.
pub fn pill(s: &State, l: &Look) -> Option<El> {
    let t = s.toast.active()?;
    let pal = palette(is_dark(s));
    let persistent = t.is_persistent();
    let pad_right = if t.action.is_some() || persistent { 10.0 } else { 14.0 };

    let lead = match t.kind {
        ToastKind::Error => icon(&icons::ALERT, 15.0).color(pal.error_icon).label("Error"),
        ToastKind::Success => icon(&icons::CHECK, 14.0).color(pal.ink).label("Done"),
        ToastKind::Info => el().size(6.0, 6.0).radius(3.0).fill(pal.muted),
    };

    let msg = text(t.message.clone())
        .font(l.font(13.0, 500.0))
        .color(pal.ink)
        .wrap()
        .max_w(PILL_MAX_W - 140.0);

    let mut p = row()
        .key("notice")
        .role(if t.kind == ToastKind::Error { "alert" } else { "status" })
        .min_h(38.0)
        .max_w(PILL_MAX_W)
        .pl(14.0)
        .pr(pad_right)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .radius(20.0)
        .fill(pal.bg)
        .edge((1.0, pal.border))
        .shade(Some(pal.shadow))
        .transition(Transition::offset(0.0, 8.0).combined(Transition::opacity()))
        .on_hover_change(|s: &mut State, inside: bool, tx: &mut Tx| {
            if s.toast.set_hovered(inside) {
                s.toast_last_tick = if inside { None } else { Some(std::time::Instant::now()) };
                if let Some(ms) = s.toast.next_wake_ms() {
                    tx.wake_after(std::time::Duration::from_millis(ms.max(16)));
                }
            }
        })
        .on_layout(|s: &mut State, r: [f32; 4]| {
            let sz = [r[2].ceil(), r[3].ceil()];
            if sz[0] > 1.0 && sz[1] > 1.0 && s.toast_pill_size != Some(sz) {
                s.toast_pill_size = Some(sz);
            }
        })
        .child(lead)
        .child(msg);

    if let Some(action) = &t.action {
        let act = action.clone();
        let label = act.label();
        let a11y_label = match &act {
            lointain_core::toast::ToastAction::Undo => "Undo the move",
            lointain_core::toast::ToastAction::RetryDownload(_) => "Retry download",
            lointain_core::toast::ToastAction::OpenConfig => "Open config folder",
        };
        p = p.child(
            row()
                .key("toast-action")
                .h(24.0)
                .px(10.0)
                .center_y()
                .radius(12.0)
                .role("button")
                .label(a11y_label)
                .fill(pal.btn_fill)
                .hover_fill(pal.btn_hover)
                .cursor(Cursor::Pointer)
                .on_press_tx(move |s: &mut State, tx| {
                    s.run_toast_action(&act, tx);
                    tx.animated();
                })
                .child(text(label).font(l.font(12.0, 600.0)).color(pal.ink)),
        );
    }

    if persistent {
        p = p.child(
            row()
                .key("toast-dismiss")
                .size(22.0, 22.0)
                .center()
                .radius(11.0)
                .role("button")
                .label("Dismiss")
                .hover_fill(pal.btn_fill)
                .cursor(Cursor::Pointer)
                .on_press_tx(|s: &mut State, tx| {
                    s.dismiss_toast();
                    tx.animated();
                })
                .child(icon(&icons::CLOSE, 12.0).color(pal.muted)),
        );
    }

    Some(p)
}

/// Inline bottom-center toast layer for headless snapshots and tests (`s.bar_inline`).
pub fn inline_layer(s: &State, l: &Look) -> Option<El> {
    let p = pill(s, l)?;
    let g = s.theme.layout.gutter;
    let v = s.sidebar_shown.clamp(0.0, 1.0);
    let left = s.theme.layout.sidebar_width * v + g * (1.0 - v);
    let bottom = g + BOTTOM_INSET;
    Some(
        col()
            .w_full()
            .h_full()
            .pl(left)
            .pr(g)
            .pb(bottom)
            .justify_end()
            .items_center()
            .child(p),
    )
}

/// View for the live non-activating toast overlay window (`overlay::TOAST_KEY`).
pub fn overlay_view(s: &State, _cx: &mut Cx<State>) -> El {
    let l = if s.b.in_private() {
        crate::private::look(s)
    } else {
        Look::new(&s.theme, s.b.current().color(&s.theme))
    };
    let Some(p) = pill(s, &l) else {
        return el().w_full().h_full();
    };
    col()
        .w_full()
        .h_full()
        .pt(SHADOW_PAD_TOP)
        .pb(SHADOW_PAD_BOTTOM)
        .px(SHADOW_PAD_X)
        .items_center()
        .child(p)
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
    fn beacon_toast_palettes_meet_wcag_aa_contrast_in_light_and_dark() {
        for (label, dark, page_bg) in [
            ("light-on-white", false, Color::WHITE),
            ("dark-on-night", true, color("#12101A")),
        ] {
            let p = palette(dark);
            let surf = blend(p.bg, page_bg);
            let btn = blend(p.btn_fill, surf);
            assert!(wcag_contrast(p.ink, surf) >= 7.0, "{label}: ink contrast < 7.0");
            assert!(wcag_contrast(p.muted, surf) >= 4.5, "{label}: muted contrast < 4.5");
            assert!(wcag_contrast(p.ink, btn) >= 4.5, "{label}: button ink contrast < 4.5");
            assert!(wcag_contrast(p.error_icon, surf) >= 4.5, "{label}: coral-ember error icon contrast < 4.5");
        }
    }

    #[test]
    fn overlay_rect_centers_pill_horizontally_over_page_card() {
        let card = [252.0, 8.0, 1060.0, 844.0];
        let r = overlay_rect(card, [300.0, 40.0]);
        let card_mid_x = 252.0 + 1060.0 * 0.5;
        let win_mid_x = r[0] + r[2] * 0.5;
        assert!((card_mid_x - win_mid_x).abs() < 0.01, "must center horizontally over page card");
        let pill_bottom_y = r[1] + SHADOW_PAD_TOP as f64 + 40.0;
        let expected_bottom = 8.0 + 844.0 - BOTTOM_INSET as f64;
        assert!((pill_bottom_y - expected_bottom).abs() < 0.01, "pill must rest 20pt above card bottom");
    }
}
