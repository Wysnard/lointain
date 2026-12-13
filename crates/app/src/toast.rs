//! Bottom-center floating monochrome toast pill, modeled on Lointain's Beacon app icon palette
//! (`scripts/icon.swift`: `#F4F4F1` off-white, `#1E1E26` / `#111115` obsidian, `#54545E` slate,
//! crisp hairline rim, and `#F06449` / `#D9462B` coral-ember exclusively for the failure alert
//! icon).
//!
//! Live runs draw the pill in a tight, non-activating child `NSPanel` (`overlay::TOAST_KEY`) with
//! native `corner_radius(20.0)` and native `shadow(true)`, measured from the pill's real Rune
//! layout (`on_layout`) so CJK / wide text never clips and Latin text has zero dead space.
//! Headless runs (`s.bar_inline`) draw the identical pill inline at the same bottom-center
//! position over the page card.

use lointain_core::toast::{ToastAction, ToastKind};
use rune::{Color, Cursor, Cx, El, Transition, Tx, col, el, icon, row, text};

use crate::icons;
use crate::look::{Edges, Look, color};
use crate::state::State;

/// Vertical inset from the bottom edge of the page card to the bottom edge of the pill.
pub const BOTTOM_INSET: f32 = 20.0;
/// Horizontal side margin kept between the pill and the page card edges (even at 720×480).
pub const SIDE_MARGIN: f32 = 24.0;
/// Maximum width of the toast pill before wrapping long error messages.
pub const PILL_MAX_W: f32 = 540.0;
/// Minimum height of a single-line pill.
pub const PILL_MIN_H: f32 = 38.0;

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
            // Lifted one step above #12101A Private Night page cards so the pill floats clearly.
            bg: color("#1E1E26").alpha(0.96),
            border: color("#FFFFFF").alpha(0.18),
            ink: color("#F4F4F1"),
            muted: color("#A3A3B0"),
            btn_fill: color("#F4F4F1").alpha(0.12),
            btn_hover: color("#F4F4F1").alpha(0.20),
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
            // Beacon coral-ember tuned for >= 3.0:1 WCAG 1.4.11 non-text icon contrast on #F4F4F1.
            error_icon: color("#D9462B"),
            shadow: (10.0, 28.0, color("#0D0D10").alpha(0.14)),
        }
    }
}

/// Maximum pill width allowed inside `card_width` while keeping [`SIDE_MARGIN`] on each side.
pub fn max_pill_width(card_width: f32) -> f32 {
    (card_width - SIDE_MARGIN * 2.0).clamp(160.0, PILL_MAX_W)
}

/// Computes the tight overlay window rect (top-left content-view coordinates) matching the pill's
/// measured bounds (or `max_pill_width(card[2]) × 88` on frame 1 before `on_layout` measures the
/// real shrink-wrapped pill width and height), centered horizontally over `card` and resting
/// [`BOTTOM_INSET`] pt above its bottom edge.
pub fn overlay_rect(card: [f32; 4], measured: Option<[f32; 2]>) -> [f64; 4] {
    let [cx, cy, cw, ch] = card;
    let max_w = max_pill_width(cw);
    let [pw, ph] = match measured {
        Some([w, h]) => [w.clamp(120.0, max_w), h.clamp(PILL_MIN_H, 160.0)],
        None => [max_w, 88.0],
    };
    let x = cx + (cw - pw) * 0.5;
    let y = cy + ch - BOTTOM_INSET - ph;
    [x.max(0.0) as f64, y.max(0.0) as f64, pw as f64, ph as f64]
}

/// The toast pill element itself, shared by both the live overlay window (`inline: false`) and
/// headless inline layer (`inline: true`). Shrink-wraps its true content width up to `max_w` so
/// neither wide/CJK text nor narrow Latin text clips or leaves dead trailing space.
pub fn pill(s: &State, l: &Look, inline: bool, max_w: f32) -> Option<El> {
    let t = s.visible_toast()?;
    let pal = palette(is_dark(s));
    let persistent = t.is_persistent();
    let active_action = t.action.as_ref().filter(|a| match a {
        ToastAction::Undo => s.undo.is_some(),
        ToastAction::RetryDownload(id) => s.downloads.iter().any(|i| i.id == *id && !i.url.is_empty() && (!i.private || s.b.in_private())),
        _ => true,
    });
    let pad_right = if active_action.is_some() || persistent { 10.0 } else { 14.0 };

    let lead_w = match t.kind {
        ToastKind::Error => 15.0,
        ToastKind::Success => 14.0,
        ToastKind::Info => 6.0,
    };
    let action_w = active_action.map(|a| 8.0 + (a.label().len() as f32) * 7.2 + 22.0).unwrap_or(0.0);
    let close_w = if persistent { 8.0 + 22.0 } else { 0.0 };
    let chrome_w = 14.0 + lead_w + 8.0 + action_w + close_w + pad_right;
    let text_max_w = (max_w - chrome_w).max(120.0);

    let lead = match t.kind {
        ToastKind::Error => icon(&icons::ALERT, 15.0).color(pal.error_icon).label("Error"),
        ToastKind::Success => icon(&icons::CHECK, 14.0).color(pal.ink).label("Done"),
        ToastKind::Info => el().size(6.0, 6.0).radius(3.0).fill(pal.muted),
    };

    let msg = text(t.message.clone())
        .font(l.font(13.0, 500.0))
        .color(pal.ink)
        .wrap()
        .max_w(text_max_w)
        .min_w(0.0);

    let mut p = row()
        .key("notice")
        .role(if t.kind == ToastKind::Error { "alert" } else { "status" })
        .min_h(PILL_MIN_H)
        .max_w(max_w)
        .pl(14.0)
        .pr(pad_right)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .radius(20.0)
        .fill(pal.bg)
        .edge((1.0, pal.border))
        .transition(Transition::opacity())
        .on_hover_change(|s: &mut State, inside: bool, tx: &mut Tx| {
            if s.toast.set_hovered_for(s.b.in_private(), inside) {
                s.toast_last_clock = None;
                if let Some(ms) = s.toast.next_wake_ms() {
                    tx.wake_after(std::time::Duration::from_millis(ms.max(16)));
                }
            }
        })
        .on_layout(|s: &mut State, r: [f32; 4]| {
            let sz = [r[2].ceil(), r[3].ceil()];
            if sz[0] >= 80.0 && sz[1] >= PILL_MIN_H && s.toast_measured_size != Some(sz) {
                s.toast_measured_size = Some(sz);
            }
        })
        .child(lead)
        .child(msg);

    if inline {
        p = p.shade(Some(pal.shadow));
    }

    if let Some(action) = active_action {
        let act = action.clone();
        let label = act.label();
        let a11y_label = match &act {
            ToastAction::Undo => "Undo the move",
            ToastAction::RetryDownload(_) => "Retry download",
            ToastAction::RevealDownload(_) => "Show in Finder",
            ToastAction::ReloadPage(_) => "Reload page",
            ToastAction::OpenConfig => "Open config folder",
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
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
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
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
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
    if s.welcome.open {
        return None;
    }
    let g = s.theme.layout.gutter;
    let v = s.sidebar_shown.clamp(0.0, 1.0);
    let on_right = crate::view::sidebar_on_right(s);
    let (left, right) = if on_right {
        (g, s.theme.layout.sidebar_width * v + g * (1.0 - v))
    } else {
        (s.theme.layout.sidebar_width * v + g * (1.0 - v), g)
    };
    let win_w = s.slot.map(|r| r[0] + r[2] + right).unwrap_or(crate::WINDOW.0);
    let card_w = (win_w - left - right).max(160.0);
    let p = pill(s, l, true, max_pill_width(card_w))?;
    let bottom = g + BOTTOM_INSET;
    Some(
        col()
            .key("toast-layer")
            .w_full()
            .h_full()
            .pl(left + SIDE_MARGIN)
            .pr(right + SIDE_MARGIN)
            .pb(bottom)
            .justify_end()
            .items_center()
            .child(p),
    )
}

/// View for the live non-activating toast overlay panel (`overlay::TOAST_KEY`).
pub fn overlay_view(s: &State, _cx: &mut Cx<State>) -> El {
    if s.welcome.open {
        return el().w_full().h_full();
    }
    let l = if s.b.in_private() {
        crate::private::look(s)
    } else {
        Look::new(&s.theme, s.b.current().color(&s.theme))
    };
    let card_w = s.slot.map(|r| r[2]).unwrap_or(crate::WINDOW.0);
    let Some(p) = pill(s, &l, false, max_pill_width(card_w)) else {
        return el().w_full().h_full();
    };
    col().w_full().h_full().justify_end().items_center().child(p)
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
            // Non-text UI icon contrast (WCAG 1.4.11 >= 3.0:1).
            assert!(wcag_contrast(p.error_icon, surf) >= 3.0, "{label}: coral-ember error icon contrast < 3.0");
        }
    }

    #[test]
    fn overlay_rect_uses_measured_size_and_keeps_24pt_side_margin() {
        let card = [252.0, 8.0, 1060.0, 844.0];
        // Before layout measures, frame 1 opens wide enough for unconstrained layout.
        let r0 = overlay_rect(card, None);
        assert_eq!(r0[2], PILL_MAX_W as f64);
        // After layout measures a 382×40 pill, the window snaps to exact 382×40 centered.
        let r1 = overlay_rect(card, Some([382.0, 40.0]));
        assert_eq!(r1[2], 382.0);
        assert_eq!(r1[3], 40.0);
        let card_mid_x = 252.0 + 1060.0 * 0.5;
        let win_mid_x = r1[0] + r1[2] * 0.5;
        assert!((card_mid_x - win_mid_x).abs() < 0.01);
        let pill_bottom_y = r1[1] + r1[3];
        let expected_bottom = 8.0 + 844.0 - BOTTOM_INSET as f64;
        assert!((pill_bottom_y - expected_bottom).abs() < 0.01);
        // Minimum window (720×480 with 252 sidebar -> card width 460) keeps 24pt side margins.
        let small = [252.0, 8.0, 460.0, 464.0];
        let rs = overlay_rect(small, Some([540.0, 56.0]));
        assert_eq!(rs[2], 460.0 - SIDE_MARGIN as f64 * 2.0);
    }
}
