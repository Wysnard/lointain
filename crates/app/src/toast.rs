//! Space-tinted action feedback. Live panels use native glass and headless scenes
//! composite the same translucent tint over the page.

use lointain_core::toast::{Toast, ToastAction, ToastKind, ToastSource};
use rune::{Color, Cursor, Cx, El, Icon, Transition, Tx, col, el, icon, row, text};

use crate::icons;
use crate::look::{Edges, Look, color};
use crate::state::State;

/// Vertical inset from the bottom edge of the page card to the bottom edge of the pill.
pub const BOTTOM_INSET: f32 = 20.0;
/// Horizontal side margin kept between the pill and the page card edges (even at 720×480).
pub const SIDE_MARGIN: f32 = 24.0;
/// Maximum width of the toast pill before wrapping long error messages.
pub const PILL_MAX_W: f32 = 540.0;
/// The same for a task's answer.
pub const ANSWER_MAX_W: f32 = 660.0;
/// Minimum height of a single-line pill.
pub const PILL_MIN_H: f32 = 40.0;

/// Single browser tab outline icon for single-tab close/sleep confirmations (24×24 stroke).
static TAB_CLOSED_ICON: Icon = Icon::svg(
    "toast-tab-closed",
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M3.5 9.5h17"/></svg>"##,
);

pub const RADIUS: f32 = 13.0;

/// Shared by the inline renderer and the floating panel.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: Color,
    pub border: Color,
    pub ink: Color,
    pub muted: Color,
    pub action_ink: Color,
    pub btn_fill: Color,
    pub btn_hover: Color,
    pub error_icon: Color,
    pub shadow: (f32, f32, Color),
}

/// Browser feedback follows the chrome, independently of the website's color scheme.
pub fn is_dark(s: &State) -> bool {
    (s.b.in_private() && crate::private::is_night(s)) || s.theme.dark()
}

fn surface(s: &State, l: &Look, reduced: bool) -> Palette {
    // The private frame stays solid. The floating panel only blurs its own page.
    let glass = if reduced { 0.0 } else {
        crate::appearance::preview_glass(s).unwrap_or_else(|| s.config.glass())
    };
    palette(is_dark(s), l.wash, glass)
}

fn palette(dark: bool, wash: Color, glass: f32) -> Palette {
    use crate::look::mix_oklab;
    let glass = glass.clamp(0.0, 0.65);
    if dark {
        Palette {
            // Even a white document behind the panel must leave the coral glyph legible.
            bg: mix_oklab(color("#1A1627"), wash, 0.14).alpha(1.0 - glass * 0.12),
            border: Color::WHITE.alpha(0.18),
            ink: color("#FAF8FF"),
            muted: color("#D3CDE4"),
            action_ink: color("#E4D9FF"),
            btn_fill: color("#59516F").alpha(0.42),
            btn_hover: color("#59516F").alpha(0.75),
            error_icon: color("#FF927C"),
            shadow: (2.0, 8.0, Color::BLACK.alpha(0.20)),
        }
    } else {
        Palette {
            bg: mix_oklab(Color::WHITE, wash, 0.34).alpha(1.0 - glass * 0.38),
            border: color("#282135").alpha(0.13),
            ink: color("#1D1C22"),
            muted: color("#48464F"),
            action_ink: color("#24212C"),
            btn_fill: Color::WHITE.alpha(0.48),
            btn_hover: Color::WHITE.alpha(0.85),
            error_icon: color("#A13020"),
            shadow: (2.0, 8.0, color("#181028").alpha(0.08)),
        }
    }
}

/// Maximum pill width allowed inside `card_width` while keeping [`SIDE_MARGIN`] on each side, and
/// no wider than `cap` ([`cap`]).
pub fn max_pill_width(card_width: f32, cap: f32) -> f32 {
    (card_width - SIDE_MARGIN * 2.0).clamp(160.0, cap)
}

/// How wide the notice on screen may grow. An agent's answer gets room for its sentence, so the
/// last word does not stand on a line of its own.
pub fn cap(s: &State) -> f32 {
    let answer = s.visible_toast().is_some_and(|t| matches!(t.source, lointain_core::toast::ToastSource::Answer(_)));
    if answer { ANSWER_MAX_W } else { PILL_MAX_W }
}

/// Computes the tight overlay window rect (top-left content-view coordinates) matching the pill's
/// measured bounds (or `max_pill_width(card[2], cap) × 88` on frame 1 before `on_layout` measures the
/// real shrink-wrapped pill width and height), centered horizontally over `card` and resting
/// [`BOTTOM_INSET`] pt above its bottom edge.
pub fn overlay_rect(card: [f32; 4], measured: Option<[f32; 2]>, cap: f32) -> [f64; 4] {
    let [cx, cy, cw, ch] = card;
    let max_w = max_pill_width(cw, cap);
    let [pw, ph] = match measured {
        Some([w, h]) => [w.clamp(120.0, max_w), h.clamp(PILL_MIN_H, 160.0)],
        None => [max_w, 88.0],
    };
    let x = cx + (cw - pw) * 0.5;
    let y = cy + ch - BOTTOM_INSET - ph;
    [x.max(0.0) as f64, y.max(0.0) as f64, pw as f64, ph as f64]
}

/// Picks the contextual leading icon and its width for `t`.
/// Only [`ToastKind::Error`] uses coral red; all other leading icons stay calm in `pal.muted`.
fn lead_icon(t: &Toast, pal: Palette) -> (El, f32) {
    if t.kind == ToastKind::Error {
        return (icon(&icons::ALERT, 15.0).color(pal.error_icon).label("Error").shrink_by(0.0), 15.0);
    }
    // First: an agent's words are in this one, and none of them may pick its mark.
    if matches!(t.source, ToastSource::Answer(_)) {
        // Lointain's own words come first: an agent's quote cannot start the message so.
        if t.message.starts_with("Claude Code could not") {
            return (icon(&icons::ALERT, 15.0).color(pal.muted).label("Did not finish").shrink_by(0.0), 15.0);
        }
        return (icon(&icons::CHECK, 15.0).color(pal.muted).label("Answered").shrink_by(0.0), 15.0);
    }
    if matches!(t.source, ToastSource::Download(_)) {
        let (ic, lbl) = if t.kind == ToastKind::Success {
            (&icons::CHECK, "Done")
        } else if t.message.starts_with("Paused ") {
            (&icons::PAUSE, "Paused")
        } else {
            (&icons::DOWNLOAD, "Download")
        };
        return (icon(ic, 15.0).color(pal.muted).label(lbl).shrink_by(0.0), 15.0);
    }
    if matches!(t.source, ToastSource::Keychain) {
        return (icon(&icons::KEY, 15.0).color(pal.muted).label("Keychain").shrink_by(0.0), 15.0);
    }
    if t.message.contains("tabs closed") || t.message.contains("tabs asleep") || t.message.contains("tabs moved") {
        return (icon(&icons::STACK, 15.0).color(pal.muted).label("Tabs").shrink_by(0.0), 15.0);
    }
    if t.message.starts_with("Tab closed") || t.message.contains("tab asleep") {
        return (icon(&TAB_CLOSED_ICON, 15.0).color(pal.muted).label("Tab").shrink_by(0.0), 15.0);
    }
    if t.message.starts_with("Moved ") || t.message.starts_with("Kept ") {
        return (icon(&icons::MOVE_SPACE, 15.0).color(pal.muted).label("Moved").shrink_by(0.0), 15.0);
    }
    if t.message.starts_with("Let go of ") {
        return (icon(&icons::ARCHIVE, 15.0).color(pal.muted).label("Let go").shrink_by(0.0), 15.0);
    }
    match t.kind {
        ToastKind::Success => (icon(&icons::CHECK, 15.0).color(pal.muted).label("Done").shrink_by(0.0), 15.0),
        ToastKind::Info => (el().size(6.0, 6.0).radius(3.0).fill(pal.muted).shrink_by(0.0), 6.0),
        ToastKind::Error => unreachable!(),
    }
}

fn on_control_focus_change(control: u8) -> impl Fn(&mut State, bool, &mut Tx) + 'static {
    move |s: &mut State, focused: bool, tx: &mut Tx| {
        if s.toast.set_control_focused_for(s.b.in_private(), control, focused) {
            s.toast_last_clock = None;
            if let Some(ms) = s.toast.next_wake_ms() {
                tx.wake_after(std::time::Duration::from_millis(ms.max(16)));
            }
        }
    }
}

/// The toast pill element itself, shared by both the live overlay window (`inline: false`) and
/// headless inline layer (`inline: true`). Shrink-wraps its true content width up to `max_w` so
/// neither wide/CJK text nor narrow Latin text clips or leaves dead trailing space.
fn pill(s: &State, l: &Look, pal: Palette, inline: bool, max_w: f32, reduced_motion: bool) -> Option<El> {
    let t = s.visible_toast()?;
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
    let pad_left = 12.0;
    let pad_right = 6.0;
    let gap = 9.0;

    let (lead, lead_w) = lead_icon(t, pal);
    let action_w = active_action
        .map(|a| gap + 16.0 + (a.label().chars().count() as f32) * 7.2)
        .unwrap_or(0.0);
    let close_w = gap + 26.0 - if active_action.is_some() { 3.0 } else { 0.0 };
    let chrome_w = pad_left + lead_w + gap + action_w + close_w + pad_right;
    let text_max_w = (max_w - chrome_w).max(100.0);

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
        .pl(pad_left)
        .pr(pad_right)
        .py(5.0)
        .gap(gap)
        .center_y()
        .radius(RADIUS)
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
        });

    if inline {
        p = p.fill(pal.bg).edge((1.0, pal.border)).shade(Some(pal.shadow));
    } else if pal.bg.a < 1.0 {
        // A native material drops its element's own fill, so the tint (and the rim over it) is
        // a layer of its own over the glass, under the text.
        p = p.system_material(rune::SystemMaterial::Glass).child(
            el().key("toast-tint")
                .w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .radius(RADIUS)
                .continuous_corners()
                .fill(pal.bg)
                .edge((1.0, pal.border)),
        );
    } else {
        p = p.fill(pal.bg).edge((1.0, pal.border));
    }
    p = p.child(lead).child(msg);

    if let Some(action) = active_action {
        let act = action.clone();
        let label = act.label();
        let a11y_label = match &act {
            ToastAction::Undo => "Undo the move",
            ToastAction::RetryDownload(_) => "Retry download",
            ToastAction::RevealDownload(_) => "Show in Finder",
            ToastAction::ReloadPage(_) => "Reload page",
            ToastAction::OpenConfig => "Open config folder",
            ToastAction::OpenSettings => "Open Settings",
            ToastAction::OpenInSpace { .. } => "Open this page in the Space where you are signed in",
            ToastAction::ShowQuestion(_) => "Show the agent's question",
            ToastAction::ReadAnswer(_) => "Read the whole answer",
            ToastAction::CopyAnswer(_) => "Copy the answer",
        };
        p = p.child(
            row()
                .key("toast-action")
                .h(28.0)
                .px(8.0)
                .center_y()
                .radius(7.0)
                .role("button")
                .label(a11y_label)
                .focusable(true)
                .focus_ring(2.0, 1.0, pal.action_ink)
                .press_on_return()
                .tab_always(true)
                .fill(pal.btn_fill)
                .hover_fill(pal.btn_hover)
                .cursor(Cursor::Pointer)
                .shrink_by(0.0)
                .on_focus_change(on_control_focus_change(0))
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    s.run_toast_action(&act, tx);
                    if reduced_motion {
                        tx.instant();
                    } else {
                        tx.animated();
                    }
                })
                .child(text(label).font(l.font(12.5, 600.0)).color(pal.action_ink)),
        );
    }

    p = p.child(
        row()
            .key("toast-dismiss")
            .size(26.0, 28.0)
            .ml(if active_action.is_some() { -3.0 } else { 0.0 })
            .center()
            .radius(7.0)
            .role("button")
            .label("Dismiss")
            .focusable(true)
            .focus_ring(2.0, 1.0, pal.action_ink)
            .press_on_return()
            .tab_always(true)
            .hover_fill(pal.btn_fill)
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_focus_change(on_control_focus_change(1))
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.dismiss_toast();
                if reduced_motion {
                    tx.instant();
                } else {
                    tx.animated();
                }
            })
            .child(icon(&icons::CLOSE, 12.0).color(pal.muted)),
    );

    Some(p)
}

/// Inline bottom-center toast layer for headless snapshots and tests (`s.bar_inline`).
pub fn inline_layer(s: &State, l: &Look, cx: &Cx<State>) -> Option<El> {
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
    let pal = surface(s, l, cx.system_reduced_transparency());
    let p = pill(s, l, pal, true, max_pill_width(card_w, cap(s)), cx.system_reduced_motion())?;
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
    let pal = surface(s, &l, cx.system_reduced_transparency());
    cx.focus_ring(2.0, 1.0, pal.action_ink);
    let Some(p) = pill(s, &l, pal, false, max_pill_width(card_w, cap(s)), reduced_motion) else {
        return el().w_full().h_full();
    };
    col().w_full().h_full().justify_end().items_center().child(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::wcag::{blend, wcag_contrast};

    /// The live panel's native glass drops the pill's own fill, so the tint and rim must be a
    /// layer of their own, painted before (under) the text, or a dark Mac shows dark ink on
    /// dark glass.
    #[test]
    fn live_glass_pill_keeps_its_tint_on_a_layer_under_the_text() {
        use rune::{Env, Runtime};
        let mut s = State::demo();
        s.config.transparency = "medium".into();
        s.notify_success("Link copied");
        let mut rt = Runtime::new(s, overlay_view, (360.0, 40.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        let els = rt.elements();
        let at = |key: &str| els.iter().position(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key}"));
        let (pill, tint) = (&els[at("notice")], &els[at("toast-tint")]);
        assert_eq!(pill.fill.a, 0.0, "the glass element carries no fill of its own");
        assert!(tint.fill.a > 0.0 && tint.fill.a < 1.0 && tint.border_color.is_some());
        assert_eq!(tint.rect, pill.rect);
        let text = els.iter().position(|e| e.text.as_deref() == Some("Link copied")).expect("message");
        assert!(at("toast-tint") < text, "the tint draws under the message");
    }

    #[test]
    fn tint_tracks_space_and_transparency_without_losing_contrast() {
        let mut s = State::demo();
        let lilac = Look::new(&s.theme, "#B9A3E3");
        let blue = Look::new(&s.theme, "#8FB3E6");
        assert_ne!(surface(&s, &lilac, false).bg, surface(&s, &blue, false).bg);
        assert_eq!(surface(&s, &lilac, true).bg.a, 1.0);
        let mut previous = 1.01;
        for level in ["none", "low", "medium", "high"] {
            s.config.transparency = level.into();
            let bg = surface(&s, &lilac, false).bg;
            assert!(bg.a < previous);
            previous = bg.a;
        }
        for hex in ["#000000", "#FF0000", "#0000FF", "#FFFFFF", "#B9A3E3"] {
            let p = surface(&s, &Look::new(&s.theme, hex), false);
            let bg = blend(p.bg, Color::BLACK);
            assert!(wcag_contrast(p.ink, bg) >= 4.5);
            assert!(wcag_contrast(p.error_icon, bg) >= 3.0, "{hex}");
        }
        s.b.open_private("Private");
        assert!(is_dark(&s));
        let p = surface(&s, &crate::private::look(&s), false);
        let bg = blend(p.bg, Color::WHITE);
        assert!(wcag_contrast(p.ink, bg) >= 4.5);
        assert!(wcag_contrast(p.error_icon, bg) >= 3.0);
    }

    #[test]
    fn beacon_toast_palettes_meet_wcag_aa_contrast_in_light_and_dark() {
        for (label, dark, page_bg) in [
            ("light-on-white", false, Color::WHITE),
            ("dark-on-night", true, color("#12101A")),
        ] {
            let p = palette(dark, color("#B9A3E3"), 0.65);
            let surf = blend(p.bg, page_bg);
            let btn = blend(p.btn_fill, surf);
            let btn_hover = blend(p.btn_hover, surf);
            assert!(wcag_contrast(p.ink, surf) >= 7.0, "{label}: ink contrast < 7.0");
            assert!(wcag_contrast(p.muted, surf) >= 4.5, "{label}: muted contrast < 4.5");
            assert!(wcag_contrast(p.action_ink, btn) >= 7.0, "{label}: action ink on resting pill < 7.0");
            assert!(wcag_contrast(p.action_ink, btn_hover) >= 4.5, "{label}: action ink on hover pill < 4.5");
            // Non-text UI icon contrast (WCAG 1.4.11 >= 3.0:1).
            assert!(wcag_contrast(p.error_icon, surf) >= 3.0, "{label}: coral-ember error icon contrast < 3.0");
        }
    }

    #[test]
    fn overlay_rect_uses_measured_size_and_keeps_24pt_side_margin() {
        let card = [252.0, 8.0, 1060.0, 844.0];
        // Before layout measures, frame 1 opens wide enough for unconstrained layout.
        let r0 = overlay_rect(card, None, PILL_MAX_W);
        assert_eq!(r0[2], PILL_MAX_W as f64);
        // After layout measures a 382×40 pill, the window snaps to exact 382×40 centered.
        let r1 = overlay_rect(card, Some([382.0, 40.0]), PILL_MAX_W);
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
        let rs = overlay_rect(small, Some([540.0, 56.0]), PILL_MAX_W);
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

    #[test]
    fn contextual_icons_and_distinct_targets_for_close_copy_and_error() {
        use rune::{App, Env};

        // 1. Bulk close -> Tabs icon + 28pt Undo pill button.
        let mut s = State::demo();
        let sp = s.b.active_space;
        let t1 = s.b.new_tab(sp, "https://example.com/1").unwrap();
        let t2 = s.b.new_tab(sp, "https://example.com/2").unwrap();
        let t3 = s.b.new_tab(sp, "https://example.com/3").unwrap();
        s.tab_selection.space = Some(sp);
        s.tab_selection.tabs.extend([t1, t2, t3]);
        s.close_selected_tabs();
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(crate::spec()).headless_runtime((720.0, 480.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let els = rt.elements();
        assert!(els.iter().any(|e| e.label.as_deref() == Some("Tabs")), "bulk close must show stacked Tabs icon");
        let act = els.iter().find(|e| e.key.as_deref() == Some("toast-action")).expect("Undo pill button");
        assert!((act.rect[3] - 28.0).abs() < 0.5, "Undo target height should be 28pt, got {}", act.rect[3]);

        // 2. Link copied -> Done check icon, no action button.
        rt.update(|s, _| s.notify_success("Link copied"));
        rt.frame(1.0 / 60.0);
        let els = rt.elements();
        assert!(els.iter().any(|e| e.label.as_deref() == Some("Done")), "Link copied must show check icon");
        assert!(els.iter().all(|e| e.key.as_deref() != Some("toast-action") || e.exiting));

        // 3. Private tab close -> Tab icon, omits private page title/URL.
        let mut s = State::demo();
        let (priv_id, _) = s.b.open_private("Private");
        let _ = s.b.new_tab(priv_id, "https://secret.example/banking");
        let extra = s.b.new_tab(priv_id, "https://secret.example/tax-return").unwrap();
        s.close(extra);
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(crate::spec()).headless_runtime((720.0, 480.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let els = rt.elements();
        assert!(els.iter().any(|e| e.label.as_deref() == Some("Tab")), "single close must show Tab icon");
        assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Tab closed"));
    }

    #[test]
    fn keyboard_focus_on_toast_controls_pauses_auto_dismiss() {
        use rune::{App, Env};

        let mut s = State::demo();
        if let Some(id) = s.b.current().tabs.last().copied() {
            s.close(id);
        }
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(crate::spec()).headless_runtime((1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.visible_toast().is_some());

        // Focus Undo button via Rune focus API and advance virtual clock past ACTION_MS (7s).
        rt.update(|_, tx| tx.focus("toast-action", true));
        rt.frame(0.5);
        assert!(rt.state.visible_toast().is_some_and(|t| t.focused), "toast must record keyboard focus");
        rt.frame(12.0);
        assert!(rt.state.visible_toast().is_some(), "focused toast must not auto-dismiss");

        // Move keyboard focus away and confirm remaining lifetime expires cleanly.
        rt.update(|_, tx| tx.blur());
        rt.frame(12.1);
        assert!(rt.state.visible_toast().is_some_and(|t| !t.focused), "blur must resume auto-dismiss");
        rt.frame(20.0);
        assert!(rt.state.visible_toast().is_none(), "toast must expire after keyboard focus leaves");
    }
}
