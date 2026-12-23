//! The command bar's look: its tokens, key caps and the result row. Shells and styling only; the
//! caller adds keys, labels and what choosing a row does (the browser's `bar.rs`, the site's hero).

use rune::{Color, El, el, icon, row, text};

use crate::{Look, ModeTone, icons};

// ---- Tokens -------------------------------------------------------------------------------------

/// A result row: one line, the detail beside the title.
pub const RESULT_ROW: f32 = 43.0;

/// The height of the small buttons for the tab on screen.
pub const HERE_H: f32 = 30.0;

/// Subtle hairline used inside the command bar (header bottom, section dividers).
pub fn line(l: &Look) -> Color {
    if l.dark { l.line } else { l.ink.alpha(0.07) }
}

/// Soft slate-charcoal tint for neutral bar icons on Air light, matching the refined palette.
pub fn icon_ink(l: &Look) -> Color {
    if l.dark { l.muted } else { l.ink.alpha(0.75) }
}

/// Lighter secondary metadata colour for result subtitles and counts, keeping >= 4.5:1 WCAG AA
/// contrast on both unselected and selected rows in Air and Private Night.
pub fn meta(l: &Look, selected: bool) -> Color {
    if l.dark {
        if selected { l.muted } else { l.muted.alpha(0.86) }
    } else {
        l.muted.alpha(0.92)
    }
}

/// Selected row wash: quiet soft ink tint (`#17171710` on Air light, subtle lift on dark).
pub fn selected_wash(l: &Look) -> Color {
    if l.dark { l.wash(0.085) } else { l.ink.alpha(0.063) }
}

/// A result row's corner radius under a bar of radius `bar_radius`.
pub fn row_radius(bar_radius: f32) -> f32 {
    (bar_radius - 6.0).max(4.0)
}

// ---- Key caps -----------------------------------------------------------------------------------

/// The cap's fill, rim and ink at rest.
fn cap_colors(l: &Look) -> (Color, Color, Color) {
    if l.dark {
        (l.ink.alpha(0.08), l.line, l.muted)
    } else {
        (Color::WHITE.alpha(0.76), Color::BLACK.alpha(0.13), l.ink.alpha(0.80))
    }
}

fn cap(bg: Color, border: Color, child: El) -> El {
    row().h(20.0).px(5.5).center_y().radius(5.0).fill(bg).border(1.0, border).child(child)
}

/// A small tactile key cap ("esc", "⌘T", "↵").
pub fn key_cap(l: &Look, keys: &str) -> El {
    let (bg, border, ink) = cap_colors(l);
    cap(bg, border, text(keys.to_string()).font(l.font(11.0, 500.0)).color(ink))
}

/// The Return cap at the end of the selected row, in the danger tone when Enter destroys something.
pub fn return_cap(l: &Look, danger: bool) -> El {
    let (bg, border, ink) = if danger {
        let dt = l.danger_tone();
        (if l.dark { dt.fill } else { Color::WHITE.alpha(0.80) }, dt.border, dt.ink)
    } else {
        cap_colors(l)
    };
    cap(bg, border, icon(&icons::RETURN, 12.0).color(ink))
}

/// The digit that runs a row ("⌘3"), at its trailing edge: plain and in one column, so it never
/// reads as the command's own shortcut, which is a key cap.
pub fn row_number(l: &Look, n: usize) -> El {
    row().w(22.0).shrink_by(0.0).center_y().child(text(format!("⌘{n}")).font(l.font(11.5, 450.0).features("'tnum' 1")).color(meta(l, false)))
}

/// A footer hint: a key cap and what it does.
pub fn hint(l: &Look, keys: &str, what: &str) -> El {
    row()
        .key(format!("foot-{keys}"))
        .gap(6.0)
        .center_y()
        .child(key_cap(l, keys))
        .child(text(what.to_string()).font(l.font(12.0, 450.0)).color(l.muted))
}

// ---- Result row ---------------------------------------------------------------------------------

/// The result row's shell under a bar of radius `bar_radius`: lead, words, then trailing cues.
pub fn result_row(bar_radius: f32) -> El {
    row().w_full().h(RESULT_ROW).px(13.0).gap(12.0).center_y().radius(row_radius(bar_radius))
}

/// The 20×20 slot the row's icon sits in.
pub fn result_lead(icon: El) -> El {
    row().size(20.0, 20.0).shrink_by(0.0).center().child(icon)
}

/// A small button in the bar for one thing to do to the tab on screen: its glyph, a word or two and
/// its key. `on` when the keys are on it.
pub fn here_pill(l: &Look, glyph: &'static rune::Icon, word: &str, keys: &str, on: bool) -> El {
    let mut p = row()
        .h(HERE_H)
        .px(10.0)
        .gap(7.0)
        .center_y()
        .shrink_by(0.0)
        .radius(8.0)
        .fill(l.ink.alpha(if on { 0.10 } else { 0.05 }))
        .border(1.5, if on { l.accent } else { Color::TRANSPARENT })
        .child(icon(glyph, 14.0).color(if on { l.ink } else { icon_ink(l) }).shrink_by(0.0))
        .child(text(word.to_string()).font(l.font(13.0, if on { 600.0 } else { 500.0 })).color(l.ink));
    if !keys.is_empty() {
        p = p.child(text(keys.to_string()).font(l.font(11.5, 450.0)).color(meta(l, false)));
    }
    p
}

/// The title's type: semibold on the selected row.
pub fn title_font(l: &Look, selected: bool) -> rune::TextStyle {
    l.font(14.0, if selected { 600.0 } else { 450.0 })
}

/// The row's title in `ink`.
pub fn result_title(l: &Look, title: impl Into<String>, selected: bool, ink: Color) -> El {
    text(title.into()).font(title_font(l, selected)).color(ink).truncate().min_w(0.0).shrink_by(1.0)
}

/// The title, and the detail beside it when there is one.
pub fn result_words(l: &Look, title: El, detail: &str, selected: bool) -> El {
    if detail.is_empty() {
        title.grow(1.0)
    } else {
        row()
            .grow(1.0)
            .min_w(0.0)
            .gap(10.0)
            .center_y()
            .child(title)
            .child(text(detail.to_string()).font(l.font(12.0, 400.0)).color(meta(l, selected)).truncate().min_w(0.0).shrink_by(4.0))
    }
}

/// The fine 2pt marker flush at the selected row's leading edge, on a row `h` tall.
pub fn marker(l: &Look, ink: Color, h: f32) -> El {
    el().key("row-marker").absolute(0.0, (h - 16.0) / 2.0).size(2.0, 16.0).radius(1.0).fill(if l.dark { ink } else { ink.alpha(0.95) })
}

/// Lights the selected row: its wash and the leading marker (the danger tone's when `danger`).
pub fn select_row(r: El, l: &Look, danger: Option<ModeTone>) -> El {
    r.fill(danger.map_or_else(|| selected_wash(l), |dt| dt.row_fill)).child(marker(l, danger.map_or(l.accent, |dt| dt.ink), RESULT_ROW))
}

/// What Enter does on the selected row: the verb (when there is room) and the Return cap.
pub fn action_cue(l: &Look, verb: &str, danger: Option<ModeTone>, show_verb: bool) -> El {
    let mut cue = row().shrink_by(0.0).gap(8.0).center_y();
    if show_verb {
        let ink = danger.map_or(l.muted, |dt| dt.ink);
        cue = cue.child(text(verb.to_string()).font(l.font(12.0, if danger.is_some() { 600.0 } else { 450.0 })).color(ink));
    }
    cue.child(return_cap(l, danger.is_some()))
}
