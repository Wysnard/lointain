//! What a person sets: the switch and the segmented control, and the inks they share.

use rune::{Color, Cursor, El, Key, KeyEvent, Transition, Tx, el, row, text};

use crate::{Look, color, mix_oklab};

// ---- Inks ---------------------------------------------------------------------------------------

/// Quiet structural hairline used for chrome dividers and inner row separators.
pub fn quiet_line(l: &Look) -> Color {
    if l.dark { l.line } else { l.ink.alpha(0.07) }
}

/// Accent ink for selected controls and active status labels: harmonizes with coloured spaces and
/// falls back to Air's calm slate-blue on neutral (Grey/Stone) spaces.
pub fn active_accent(l: &Look) -> Color {
    if l.dark {
        return l.space;
    }
    let lab = l.space.to_oklab();
    let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
    if chroma < 0.04 {
        mix_oklab(color(&l.t.colors.query), l.ink, 0.52)
    } else {
        mix_oklab(l.space, l.ink, 0.35)
    }
}

/// Lifted muted ink in Private night so unselected labels comfortably exceed 4.5:1 AA contrast.
pub fn muted_fg(l: &Look) -> Color {
    if l.dark { mix_oklab(l.muted, l.ink, 0.22) } else { l.muted }
}

// ---- Switch -------------------------------------------------------------------------------------

/// An on/off switch: for a setting that takes effect at once.
pub fn toggle_switch<S: 'static>(l: &Look, key: impl Into<String>, label: impl Into<String>, on: bool, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
    let track = if on { active_accent(l) } else { l.wash(0.18) };
    let thumb_x = if on { 18.0 } else { 2.0 };
    el()
        .key(key.into())
        .role("switch")
        .checked(on)
        .focusable(true)
        .label(label.into())
        .size(38.0, 22.0)
        .radius(11.0)
        .fill(track)
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(
            el()
                .size(18.0, 18.0)
                .radius(9.0)
                .fill(Color::WHITE)
                .shadow(0.0, 2.0, Color::BLACK.alpha(0.20))
                .pin(Some(thumb_x), Some(2.0), None, None)
                .transition(Transition::none()),
        )
}

// ---- Segmented control --------------------------------------------------------------------------

/// How much of a stretched segmented control a segment takes: 1 for labels of up to four
/// characters, more for longer ones, at most 1.5 ("Medium" gets 1.5, "Low" 1).
fn segment_weight(label: &str) -> f32 {
    (label.chars().count() as f32 / 4.0).clamp(1.0, 1.5)
}

/// One of a few options, all of them in view: `current` is the picked one's value. `stretch` shares
/// the width out between them. The arrow keys move the choice.
#[allow(clippy::too_many_arguments)]
pub fn segmented<S: 'static>(
    l: &Look,
    r: f32,
    key_prefix: &str,
    options: &[(&'static str, String)],
    current: &str,
    disabled: bool,
    stretch: bool,
    on_pick: impl Fn(&mut S, &'static str, &mut Tx) + Copy + 'static,
) -> El {
    let mut bar = row()
        .role("radiogroup")
        .focus_group()
        .padding(2.0)
        .gap(2.0)
        .radius(r)
        .fill(l.wash(0.055))
        .border(1.0, quiet_line(l));
    if stretch {
        bar = bar.w_full().min_w(0.0);
    }
    let vals: Vec<&'static str> = options.iter().map(|&(v, _)| v).collect();
    for (idx, &(val, ref label)) in options.iter().enumerate() {
        let on = current.eq_ignore_ascii_case(val) && !disabled;
        let mut b = row()
            .key(format!("{key_prefix}-{val}"))
            .role("radio")
            .checked(on)
            .aria_disabled(disabled)
            .focusable(!disabled)
            .focus_selected(on)
            .label(label.clone())
            .h(26.0)
            .px(if stretch { 5.0 } else { 11.0 })
            .center()
            .radius((r - 2.0).max(4.0))
            .child(
                text(label.clone())
                    .font(l.font(if stretch { 11.0 } else { 12.0 }, if on { 600.0 } else { 500.0 }))
                    .color(if on { l.ink } else { muted_fg(l) })
                    .truncate(),
            );
        if stretch {
            // Like the Appearance popover's transparency levels: a longer label ("Medium") takes
            // width from its shorter neighbours ("Low", "High") so it never truncates.
            b = b.grow(segment_weight(label)).w(0.0).min_w(0.0);
        }
        if !disabled {
            let next_val = vals[(idx + 1) % vals.len()];
            let prev_val = vals[(idx + vals.len() - 1) % vals.len()];
            let (next_key, prev_key) = (format!("{key_prefix}-{next_val}"), format!("{key_prefix}-{prev_val}"));
            b = b
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut S, tx: &mut Tx| on_pick(s, val, tx))
                .on_key(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                    Key::Right => {
                        on_pick(s, next_val, tx);
                        tx.focus(next_key.clone(), true);
                        true
                    }
                    Key::Left => {
                        on_pick(s, prev_val, tx);
                        tx.focus(prev_key.clone(), true);
                        true
                    }
                    _ => false,
                });
        }
        if on {
            b = b
                .fill(if l.dark { l.ink.alpha(0.16) } else { l.page })
                .shadow(1.0, 3.0, if l.dark { Color::BLACK.alpha(0.35) } else { Color::BLACK.alpha(0.08) });
        } else if !disabled {
            b = b.hover_fill(l.wash(0.05));
        }
        bar = bar.child(b);
    }
    if disabled { bar.opacity(0.55) } else { bar }
}
