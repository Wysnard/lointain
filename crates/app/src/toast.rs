//! Space-tinted action feedback. Live panels use native glass and headless scenes
//! composite the same translucent tint over the page.

use lointain_core::toast::{Toast, ToastAction, ToastKind, ToastSource};
use lointain_ui::notice::{Colors, Notice, colors};
use rune::{Cx, El, Icon, Transition, Tx, col, el};

use crate::icons;
use crate::look::Look;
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
pub const PILL_MIN_H: f32 = lointain_ui::notice::MIN_H;

/// Single browser tab outline icon for single-tab close/sleep confirmations (24×24 stroke).
static TAB_CLOSED_ICON: Icon = Icon::svg(
    "toast-tab-closed",
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M3.5 9.5h17"/></svg>"##,
);

pub const RADIUS: f32 = lointain_ui::notice::RADIUS;

/// Browser feedback follows the chrome, independently of the website's color scheme.
pub fn is_dark(s: &State) -> bool {
    s.b.in_private() || s.theme.dark()
}

fn surface(s: &State, l: &Look, reduced: bool) -> Colors {
    // The private frame stays solid. The floating panel only blurs its own page.
    let glass = if reduced { 0.0 } else {
        crate::appearance::preview_glass(s).unwrap_or_else(|| s.config().glass())
    };
    colors(l, glass)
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

/// The icon that says what `t` is about, and its name; `None` for a plain note.
fn lead_icon(t: &Toast) -> Option<(&'static Icon, &'static str)> {
    // First: an agent's words are in this one, and none of them may pick its mark.
    if matches!(t.source, ToastSource::Answer(_)) {
        // Lointain's own words come first: an agent's quote cannot start the message so.
        return Some(if t.message.starts_with("Your agent could not") { (&icons::ALERT, "Did not finish") } else { (&icons::CHECK, "Answered") });
    }
    if matches!(t.source, ToastSource::Download(_)) {
        return Some(if t.kind == ToastKind::Success {
            (&icons::CHECK, "Done")
        } else if t.message.starts_with("Paused ") {
            (&icons::PAUSE, "Paused")
        } else {
            (&icons::DOWNLOAD, "Download")
        });
    }
    if matches!(t.source, ToastSource::Keychain) {
        return Some((&icons::KEY, "Keychain"));
    }
    if t.message.contains("tabs closed") || t.message.contains("tabs asleep") || t.message.contains("tabs moved") {
        return Some((&icons::STACK, "Tabs"));
    }
    if t.message.starts_with("Tab closed") || t.message.contains("tab asleep") {
        return Some((&TAB_CLOSED_ICON, "Tab"));
    }
    if t.message.starts_with("Moved ") || t.message.starts_with("Kept ") {
        return Some((&icons::MOVE_SPACE, "Moved"));
    }
    if t.message.starts_with("Let go of ") {
        return Some((&icons::ARCHIVE, "Let go"));
    }
    (t.kind == ToastKind::Success).then_some((&icons::CHECK, "Done"))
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

/// How what comes by itself over the page arrives: it rises from the page's bottom edge, `by`
/// points, so it is seen to, and goes back down the same way; `still`, it is just there, then
/// gone. It is solid all the way: Rune ends every exit with a fade, held here to the last
/// hundredth, out of sight. For the layer that holds it, which leaves with it.
pub(crate) fn rise(by: f32, still: bool) -> Transition {
    let spring = rune::Spring::new(0.2, 0.0);
    if still { Transition::none() } else { Transition::offset(0.0, by).fade_last(0.01).springs(rune::SpringPair::new(spring, spring)) }
}

/// How much further than out of sight it goes: the last points of a spring are its slowest.
const BEYOND: f32 = 20.0;

/// What the notice comes out of when it is not the page's edge, up from the window's: the upper
/// edge of the agent's pill, or its card. It is cut there, as it is by its own window.
pub fn edge(s: &State) -> Option<f32> {
    let pill = crate::agent_pill::clearance(s);
    (pill > 0.0).then(|| s.theme.layout.gutter + BOTTOM_INSET + pill - crate::agent_pill::GAP)
}

/// How tall the notice is, as last laid out.
fn height(s: &State) -> f32 {
    s.toast_measured_size.map_or(PILL_MIN_H, |m| m[1])
}

/// The toast pill element itself, shared by both the live overlay window (`inline: false`) and
/// headless inline layer (`inline: true`). Shrink-wraps its true content width up to `max_w` so
/// neither wide/CJK text nor narrow Latin text clips or leaves dead trailing space.
fn pill(s: &State, l: &Look, pal: Colors, inline: bool, max_w: f32, reduced_motion: bool) -> Option<El> {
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
    let redraw = move |tx: &mut Tx| if reduced_motion { tx.instant() } else { tx.animated() };
    let mut n = Notice::new(l, t.message.clone()).colors(pal).width(max_w).error(t.kind == ToastKind::Error);
    if let Some((glyph, name)) = lead_icon(t) {
        n = n.icon(glyph, name);
    }
    if let Some(action) = active_action {
        let act = action.clone();
        let name = match &act {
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
            ToastAction::AlwaysUse(_) => "Use this agent for every task",
        };
        n = n
            .action(action.label(), move |s: &mut State, tx: &mut Tx| {
                s.run_toast_action(&act, tx);
                redraw(tx);
            })
            .with_action(|b| b.label(name).on_focus_change(on_control_focus_change(0)));
    }
    n = n
        .dismiss(move |s: &mut State, tx: &mut Tx| {
            s.dismiss_toast();
            redraw(tx);
        })
        .with_dismiss(|b| b.on_focus_change(on_control_focus_change(1)));
    let p = n
        .view(if inline { None } else { Some(|p| p.system_material(rune::SystemMaterial::Glass)) })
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
    // What is in it is there with it: left alone, Rune fades each of its parts in.
    // It rides on the agent's box (`agent_pill::clearance`), on the same spring.
    Some(p.instant_entrances().frame_motion(crate::agent_pill::GROW))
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
    // Beside a report being written, in the room left of it.
    let beside = crate::report::beside(s, card_w);
    let (card_w, right) = (card_w - beside, right + beside);
    let p = pill(s, l, pal, true, max_pill_width(card_w, cap(s)), cx.system_reduced_motion())?;
    let bottom = g + BOTTOM_INSET + crate::agent_pill::clearance(s);
    Some(
        col()
            .key("toast-layer")
            .transition(rise(height(s) + BOTTOM_INSET + g + BEYOND, cx.system_reduced_motion()))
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
    cx.focus_ring(2.0, 1.0, pal.action);
    let Some(p) = pill(s, &l, pal, false, max_pill_width(card_w, cap(s)), reduced_motion) else {
        return el().w_full().h_full();
    };
    // The window is no bigger than the notice, so it rises by its own height, out of the lower edge.
    let layer = col().key("toast-layer").w_full().h_full().justify_end().items_center().child(p);
    el().w_full().h_full().child(layer.transition(rise(height(s) + BEYOND, reduced_motion)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Color;
    use crate::look::color;
    use crate::look::wcag::{blend, wcag_contrast};

    /// The live panel's native glass drops the pill's own fill, so the tint and rim must be a
    /// layer of their own, painted before (under) the text, or a dark Mac shows dark ink on
    /// dark glass.
    #[test]
    fn live_glass_pill_keeps_its_tint_on_a_layer_under_the_text() {
        use rune::{Env, Runtime};
        let mut s = State::demo();
        let _ = s.set_setting("transparency", lointain_core::config_edit::TomlValue::Str("medium".into()));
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

    /// In its own window, no bigger than it is, the notice rises out of the lower edge, fills the
    /// window, and is gone within the 220 ms the window stays up for (`place_toast`).
    #[test]
    fn in_its_own_window_the_notice_rises_to_fill_it_and_leaves_before_it_closes() {
        use rune::{Env, Runtime};
        let mut s = State::demo();
        s.dismiss_toast();
        let mut rt = Runtime::new(s, overlay_view, (202.0, 40.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        let top = |rt: &Runtime<State>| rt.elements().into_iter().find(|e| e.key.as_deref() == Some("notice")).map(|e| (e.rect[1], e.opacity));
        rt.update(|s, tx| {
            s.notify_success("Link copied");
            tx.animated();
        });
        rt.frame(1.0 / 60.0);
        let (first, solid) = top(&rt).expect("drawn");
        assert!(first > 20.0 && solid > 0.99, "it starts under the edge: {first} {solid}");
        rt.frame(0.5);
        assert!(top(&rt).unwrap().0.abs() < 0.5, "at rest it fills the window: {:?}", top(&rt));
        rt.update(|s, tx| {
            s.dismiss_toast();
            tx.animated();
        });
        for _ in 0..13 {
            rt.frame(1.0 / 60.0);
        }
        assert!(top(&rt).is_none_or(|(y, _)| y > 38.0), "out of the window by then: {:?}", top(&rt));
    }

    #[test]
    fn tint_tracks_space_and_transparency_without_losing_contrast() {
        let mut s = State::demo();
        let lilac = Look::new(&s.theme, "#B9A3E3");
        let blue = Look::new(&s.theme, "#8FB3E6");
        assert_ne!(surface(&s, &lilac, false).fill, surface(&s, &blue, false).fill);
        assert_eq!(surface(&s, &lilac, true).fill.a, 1.0);
        let mut previous = 1.01;
        for level in ["none", "low", "medium", "high"] {
            let _ = s.set_setting("transparency", lointain_core::config_edit::TomlValue::Str(level.into()));
            let bg = surface(&s, &lilac, false).fill;
            assert!(bg.a < previous);
            previous = bg.a;
        }
        for hex in ["#000000", "#FF0000", "#0000FF", "#FFFFFF", "#B9A3E3"] {
            let p = surface(&s, &Look::new(&s.theme, hex), false);
            let bg = blend(p.fill, Color::BLACK);
            assert!(wcag_contrast(p.ink, bg) >= 4.5);
            assert!(wcag_contrast(p.error, bg) >= 3.0, "{hex}");
        }
        s.b.open_private("Private");
        assert!(is_dark(&s));
        let p = surface(&s, &crate::private::look(&s), false);
        let bg = blend(p.fill, Color::WHITE);
        assert!(wcag_contrast(p.ink, bg) >= 4.5);
        assert!(wcag_contrast(p.error, bg) >= 3.0);
    }

    #[test]
    fn beacon_toast_palettes_meet_wcag_aa_contrast_in_light_and_dark() {
        use lointain_core::theme::{Theme, night};
        let (air, dark) = (Theme::default_theme(), Theme::dark_theme());
        for (label, l, page_bg) in [
            ("light-on-white", Look::new(&air, "#B9A3E3"), Color::WHITE),
            ("dark-on-night", Look::new(&night(&air), "#B9A3E3"), color("#08060F")),
            ("dark-on-white", Look::new(&dark, "#B9A3E3"), Color::WHITE),
            ("dark-sand", Look::new(&dark, "#E2C27F"), color("#121212")),
        ] {
            let p = colors(&l, 0.65);
            let surf = blend(p.fill, page_bg);
            let btn = blend(p.action_fill, surf);
            let btn_hover = blend(p.action_hover, surf);
            assert!(wcag_contrast(p.ink, surf) >= 7.0, "{label}: ink contrast < 7.0");
            assert!(wcag_contrast(p.muted, surf) >= 4.5, "{label}: muted contrast < 4.5");
            assert!(wcag_contrast(p.action, btn) >= 7.0, "{label}: action ink on resting pill < 7.0");
            assert!(wcag_contrast(p.action, btn_hover) >= 4.5, "{label}: action ink on hover pill < 4.5");
            // Non-text UI icon contrast (WCAG 1.4.11 >= 3.0:1).
            assert!(wcag_contrast(p.error, surf) >= 3.0, "{label}: coral-ember error icon contrast < 3.0");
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
