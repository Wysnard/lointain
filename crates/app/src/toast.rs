//! Bottom-center floating monochrome Beacon notification pill, harmonized with Air Refined
//! (`#FFFFFF` paper, `#19191B` ink, `#606067` slate, crisp hairline rim) and Private Night
//! (`#211E2E` paper, `#ECE8F6` ink, `#C4BED9` slate, `#FFFFFF26` rim), with `#D9462B` / `#F06449`
//! coral exclusively for the failure alert icon.
//!
//! Live runs draw the pill in a tight, non-activating child `NSPanel` (`overlay::TOAST_KEY`) with
//! native `corner_radius(20.0)` and native `shadow(true)`, measured from the pill's real Rune
//! layout (`on_layout`) so CJK / wide text never clips and Latin text has zero dead space.
//! Headless runs (`s.bar_inline`) draw the identical pill inline at the same bottom-center
//! position over the page card.

use lointain_core::toast::{ToastAction, ToastKind, ToastSource};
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
pub const PILL_MIN_H: f32 = 39.0;

/// Monochrome Beacon tokens for the notification pill.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: Color,
    pub border: Color,
    pub ink: Color,
    pub muted: Color,
    pub divider: Color,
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

/// Beacon notification palette for Air Refined light or Private Night dark mode.
pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            // Lifted #211E2E surface matching Private Night downloads panel over #12101A page cards.
            bg: color("#211E2E").alpha(0.98),
            border: color("#FFFFFF").alpha(0.15),
            ink: color("#ECE8F6"),
            muted: color("#C4BED9"),
            divider: color("#FFFFFF").alpha(0.16),
            btn_fill: color("#FFFFFF").alpha(0.08),
            btn_hover: color("#FFFFFF").alpha(0.13),
            error_icon: color("#F06449"),
            shadow: (12.0, 32.0, color("#000000").alpha(0.56)),
        }
    } else {
        Palette {
            bg: color("#FFFFFF").alpha(0.98),
            border: color("#171717").alpha(0.11),
            ink: color("#19191B"),
            muted: color("#606067"),
            divider: color("#171717").alpha(0.12),
            btn_fill: color("#171717").alpha(0.055),
            btn_hover: color("#171717").alpha(0.09),
            // Beacon coral tuned for >= 3.0:1 WCAG 1.4.11 non-text icon contrast on #FFFFFF.
            error_icon: color("#D9462B"),
            shadow: (10.0, 30.0, color("#000000").alpha(0.13)),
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
pub fn pill(s: &State, l: &Look, inline: bool, max_w: f32, reduced_motion: bool) -> Option<El> {
    let t = s.visible_toast()?;
    let pal = palette(is_dark(s));
    let in_private = s.b.in_private();
    let active_action = t.action.as_ref().filter(|a| match a {
        ToastAction::Undo => s.can_undo_move(),
        ToastAction::RetryDownload(id) => {
            s.downloads.iter().any(|i| i.id == *id && !i.url.is_empty() && crate::downloads::is_visible(i, in_private))
        }
        ToastAction::RevealDownload(id) => {
            s.downloads.iter().any(|i| i.id == *id && !i.path.is_empty() && crate::downloads::is_visible(i, in_private))
        }
        _ => true,
    });
    let pad_right = 9.0;
    let is_download_info = t.kind == ToastKind::Info && matches!(t.source, ToastSource::Download(_));

    let lead_w = match t.kind {
        ToastKind::Error => 15.0,
        ToastKind::Success => 15.0,
        ToastKind::Info if is_download_info => 15.0,
        ToastKind::Info => 6.0,
    };
    let action_w = active_action
        .map(|a| 8.0 + 3.0 + 1.0 + 8.0 + 16.0 + (a.label().chars().count() as f32) * 7.2)
        .unwrap_or(0.0);
    let close_w = 8.0 + 24.0;
    let chrome_w = 14.0 + lead_w + 8.0 + action_w + close_w + pad_right;
    let text_max_w = (max_w - chrome_w).max(100.0);

    let lead = match t.kind {
        ToastKind::Error => icon(&icons::ALERT, 15.0).color(pal.error_icon).label("Error").shrink_by(0.0),
        ToastKind::Success => icon(&icons::CHECK, 15.0).color(pal.ink).label("Done").shrink_by(0.0),
        ToastKind::Info if is_download_info && t.message.starts_with("Paused ") => {
            icon(&icons::PAUSE, 15.0).color(pal.ink).label("Paused").shrink_by(0.0)
        }
        ToastKind::Info if is_download_info => icon(&icons::DOWNLOAD, 15.0).color(pal.ink).label("Download").shrink_by(0.0),
        ToastKind::Info => el().size(6.0, 6.0).radius(3.0).fill(pal.muted).shrink_by(0.0),
    };

    let msg = text(t.message.clone())
        .font(l.font(12.5, 480.0))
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
        .py(6.0)
        .gap(8.0)
        .center_y()
        .radius(20.0)
        .fill(pal.bg)
        .edge((1.0, pal.border))
        .transition(if reduced_motion { Transition::none() } else { Transition::opacity() })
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
        p = p
            .child(el().w(1.0).h(16.0).ml(4.0).fill(pal.divider).shrink_by(0.0))
            .child(
                row()
                    .key("toast-action")
                    .h(26.0)
                    .px(6.0)
                    .ml(-2.0)
                    .mr(-2.0)
                    .center_y()
                    .radius(6.0)
                    .role("button")
                    .label(a11y_label)
                    .focusable(true)
                    .press_on_return()
                    .tab_always(true)
                    .hover_fill(pal.btn_hover)
                    .cursor(Cursor::Pointer)
                    .shrink_by(0.0)
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        s.run_toast_action(&act, tx);
                        if reduced_motion {
                            tx.instant();
                        } else {
                            tx.animated();
                        }
                    })
                    .child(text(label).font(l.font(12.0, 580.0)).color(pal.ink)),
            );
    }

    p = p.child(
        row()
            .key("toast-dismiss")
            .size(24.0, 24.0)
            .center()
            .radius(6.0)
            .role("button")
            .label("Dismiss")
            .focusable(true)
            .press_on_return()
            .tab_always(true)
            .hover_fill(pal.btn_hover)
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.dismiss_toast();
                if reduced_motion {
                    tx.instant();
                } else {
                    tx.animated();
                }
            })
            .child(icon(&icons::CLOSE, 13.0).color(pal.muted)),
    );

    Some(p)
}

/// Inline bottom-center toast layer for headless snapshots and tests (`s.bar_inline`).
pub fn inline_layer(s: &State, l: &Look, reduced_motion: bool) -> Option<El> {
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
    let p = pill(s, l, true, max_pill_width(card_w), reduced_motion)?;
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
pub fn overlay_view(s: &State, cx: &mut Cx<State>) -> El {
    if s.welcome.open {
        return el().w_full().h_full();
    }
    let reduced_motion = cx.system_reduced_motion();
    cx.reduced_motion(reduced_motion);
    let l = if s.b.in_private() {
        crate::private::look(s)
    } else {
        Look::new(&s.theme, s.b.current().color(&s.theme))
    };
    let card_w = s.slot.map(|r| r[2]).unwrap_or(crate::WINDOW.0);
    let Some(p) = pill(s, &l, false, max_pill_width(card_w), reduced_motion) else {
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
            let btn = blend(p.btn_hover, surf);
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

    #[test]
    fn beacon_pill_actions_compact_wrapping_and_private_reveal_gating() {
        use rune::{App, Env};

        let mut s = State::demo();
        s.downloads.push(crate::downloads::Item {
            id: 7,
            name: "very-long-expedition-field-guide-2026-edition.pdf".into(),
            path: "/Users/you/Downloads/very-long-expedition-field-guide-2026-edition.pdf".into(),
            received: 8_100_000,
            total: 8_100_000,
            speed: 0,
            state: lointain_engine::DownloadState::Done,
            started: std::time::Instant::now(),
            started_unix: crate::downloads::now_unix(),
            url: "https://example.com/guide.pdf".into(),
            private: false,
        });
        s.push_toast(
            lointain_core::toast::Toast::success("Downloaded very-long-expedition-field-guide-2026-edition.pdf")
                .with_source(ToastSource::Download(7))
                .with_action(ToastAction::RevealDownload(7)),
        );
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(crate::spec()).headless_runtime((720.0, 480.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let els = rt.elements();
        let pill = els.iter().find(|e| e.key.as_deref() == Some("notice")).expect("notice pill");
        let act = els.iter().find(|e| e.key.as_deref() == Some("toast-action")).expect("Show in Finder button");
        let dis = els.iter().find(|e| e.key.as_deref() == Some("toast-dismiss")).expect("dismiss button");
        assert_eq!(pill.role, "status");
        assert_eq!(act.label.as_deref(), Some("Show in Finder"));
        assert!(act.focusable && dis.focusable, "toast controls must be keyboard focusable");
        assert!(pill.rect[0] >= 252.0 + SIDE_MARGIN - 1.0, "pill left {} must respect side margin", pill.rect[0]);
        assert!(pill.rect[0] + pill.rect[2] <= 720.0 - 8.0 - SIDE_MARGIN + 1.0, "pill right must respect side margin");
        assert!(dis.rect[0] + dis.rect[2] <= pill.rect[0] + pill.rect[2] + 0.5, "dismiss button stays inside pill");

        // Dismissing the backing download hides the dead Show in Finder button.
        rt.update(|s, _| s.downloads.clear());
        rt.frame(1.0 / 60.0);
        assert!(
            rt.elements().iter().all(|e| e.key.as_deref() != Some("toast-action") || e.exiting),
            "dead RevealDownload action must not render when download entry is absent"
        );
    }
}
