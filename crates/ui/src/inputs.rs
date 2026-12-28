//! What a person sets: the switch, the checkbox and the segmented control, and the inks they share.

use rune::{Color, Cursor, El, Icon, Transition, Tx, el, icon, row, text};

use crate::{Edges, Look, icons, mix_oklab};

// ---- Inks ---------------------------------------------------------------------------------------

/// Quiet structural hairline used for chrome dividers and inner row separators.
pub fn quiet_line(l: &Look) -> Color {
    if l.dark { l.border } else { l.foreground.alpha(0.07) }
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
        l.calm
    } else {
        mix_oklab(l.space, l.foreground, 0.35)
    }
}

/// [`active_accent`] for words, dark enough to read (>= 4.5:1) on the page and on a faint fill of it.
pub fn accent_words(l: &Look) -> Color {
    if l.deep {
        return l.command_tone().ink;
    }
    let accent = active_accent(l);
    let mut lab = accent.to_oklab();
    if l.dark || lab[0] <= 0.48 {
        return accent;
    }
    lab[0] = 0.48;
    Color::from_oklab(lab)
}

/// The ink of unselected labels.
pub fn muted_fg(l: &Look) -> Color {
    l.muted_foreground
}

// ---- Switch -------------------------------------------------------------------------------------

/// An on/off switch, for a setting that takes effect at once.
pub struct Switch<'a> {
    l: &'a Look,
    label: String,
    on: bool,
    disabled: bool,
}

impl<'a> Switch<'a> {
    /// A switch that is off. `label` is its name for a screen reader: the words beside it are the
    /// caller's.
    pub fn new(l: &'a Look, label: impl Into<String>) -> Self {
        Switch { l, label: label.into(), on: false, disabled: false }
    }

    /// Whether it is on.
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    /// Faded, and can't be changed.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The switch, which runs `f` when it is flipped: a click, Return or Space.
    pub fn press<S: 'static>(self, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let track = if self.on { on_track(self.l) } else if self.l.deep { self.l.lift(0.32) } else { self.l.wash(0.18) };
        let thumb = el().size(18.0, 18.0).radius(9.0).fill(self.l.on_dark).shade(self.l.shadow_control);
        let face = el()
            .size(38.0, 22.0)
            .shrink_by(0.0)
            .radius(11.0)
            .fill(track)
            .child(thumb.pin(Some(if self.on { 18.0 } else { 2.0 }), Some(2.0), None, None).transition(Transition::none()));
        let face = if self.disabled { face.opacity(0.45) } else { face.cursor(Cursor::Pointer) };
        rune_headless::Switch::new(self.on, face).label(self.label).disabled(self.disabled).on_toggle_tx(f).build()
    }
}

/// The track of a switch that is on: the Space's colour, deep enough in the dark for its white knob
/// to be seen on it (3:1), whichever colour that is.
fn on_track(l: &Look) -> Color {
    let accent = active_accent(l);
    if !l.deep {
        return accent;
    }
    let [light, a, b, ..] = accent.to_oklab();
    let k = (0.12 / a.hypot(b).max(1e-4)).min(1.0);
    Color::from_oklab([light.min(0.62), a * k, b * k, 1.0])
}

// ---- Checkbox -----------------------------------------------------------------------------------

/// A box to tick: for picking any number of things from a list.
pub struct Checkbox<'a> {
    l: &'a Look,
    label: String,
    on: bool,
    disabled: bool,
}

impl<'a> Checkbox<'a> {
    /// A box that is not ticked. `label` is its name for a screen reader.
    pub fn new(l: &'a Look, label: impl Into<String>) -> Self {
        Checkbox { l, label: label.into(), on: false, disabled: false }
    }

    /// Whether it is ticked.
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    /// Faded, and can't be changed.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Only what is seen: for a row that is ticked by a press anywhere on it.
    pub fn face(self) -> El {
        let l = self.l;
        let b = row().size(17.0, 17.0).center().shrink_by(0.0).radius(5.0);
        let b = if self.on {
            b.fill(l.foreground).child(icon(&icons::CHECK, 11.5).color(l.card))
        } else {
            b.fill(l.card).border(1.25, l.foreground.alpha(if l.dark { 0.45 } else { 0.32 }))
        };
        if self.disabled { b.opacity(0.45) } else { b }
    }

    /// The box, which runs `f` when it is ticked or cleared: a click, Return or Space.
    pub fn press<S: 'static>(self, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let (label, on, disabled) = (self.label.clone(), self.on, self.disabled);
        let face = if disabled { self.face() } else { self.face().cursor(Cursor::Pointer) };
        rune_headless::Checkbox::new(on, face).label(label).disabled(disabled).press_on_return(true).on_toggle_tx(f).build()
    }
}

// ---- Segmented control --------------------------------------------------------------------------

/// How much of a stretched segmented control a segment takes: 1 for labels of up to four
/// characters, more for longer ones, at most 1.5 ("Medium" gets 1.5, "Low" 1).
fn segment_weight(label: &str) -> f32 {
    (label.chars().count() as f32 / 4.0).clamp(1.0, 1.5)
}

/// One of a few options, all of them in view. The left and right arrow keys move the choice.
pub struct Segmented<'a> {
    l: &'a Look,
    key: String,
    options: Vec<(&'static str, String)>,
    icons: Vec<&'static Icon>,
    current: String,
    stretch: bool,
    disabled: bool,
}

impl<'a> Segmented<'a> {
    /// A segmented control with no options yet. `key` names it on the page: its segments are
    /// keyed `key-value`.
    pub fn new(l: &'a Look, key: impl Into<String>) -> Self {
        Segmented { l, key: key.into(), options: Vec::new(), icons: Vec::new(), current: String::new(), stretch: false, disabled: false }
    }

    /// The options, each a value and the word shown for it.
    pub fn options<T: Into<String>>(mut self, options: impl IntoIterator<Item = (&'static str, T)>) -> Self {
        self.options = options.into_iter().map(|(v, w)| (v, w.into())).collect();
        self
    }

    /// An icon for each option, in their order, shown instead of its word. The word shows when it is
    /// pointed at, and is what a screen reader says.
    pub fn icons(mut self, icons: impl IntoIterator<Item = &'static Icon>) -> Self {
        self.icons = icons.into_iter().collect();
        self
    }

    /// The value of the picked option.
    pub fn current(mut self, value: impl AsRef<str>) -> Self {
        self.current = value.as_ref().to_string();
        self
    }

    /// Fills the width it is given.
    pub fn stretch(mut self, stretch: bool) -> Self {
        self.stretch = stretch;
        self
    }

    /// Faded, and can't be changed.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The control, which runs `f` with the value of the option chosen.
    pub fn pick<S: 'static>(self, f: impl Fn(&mut S, &'static str, &mut Tx) + Copy + 'static) -> El {
        let Segmented { l, key, options, icons, current, stretch, disabled } = self;
        let r = l.t.radius.control;
        let mut bar = row().padding(2.0).gap(2.0).radius(r).fill(l.wash(0.055)).border(1.0, quiet_line(l));
        if stretch {
            bar = bar.w_full().min_w(0.0);
        }
        if disabled {
            bar = bar.opacity(0.55);
        }
        // Six words share a small pane by giving up the room beside them, each as wide as it is
        // long, not their ends.
        let crowded = options.len() > 5;
        let vals: Vec<&'static str> = options.iter().map(|&(v, _)| v).collect();
        let items = options.into_iter().enumerate().map(|(i, (val, label))| {
            let on = current.eq_ignore_ascii_case(val) && !disabled;
            let weight = if crowded { (label.chars().count() as f32 / 3.0).clamp(0.75, 1.5) } else { segment_weight(&label) };
            let ink = if on { l.foreground } else { muted_fg(l) };
            let glyph = icons.get(i);
            let words = match glyph {
                Some(glyph) => icon(glyph, 15.0).color(ink).shrink_by(0.0),
                None => text(label.clone()).font(l.font(if stretch { 11.0 } else { 12.0 }, if on { 600.0 } else { 500.0 })).color(ink).truncate(),
            };
            let mut b = row()
                .key(format!("{key}-{val}"))
                .h(26.0)
                .px(if !stretch { if glyph.is_some() { 7.5 } else { 11.0 } } else if crowded { 2.0 } else { 5.0 })
                .center()
                .radius((r - 2.0).max(4.0))
                .child(words);
            if stretch {
                // A longer word ("Medium") takes width from its shorter neighbours ("Low", "High")
                // so it never truncates.
                b = b.grow(weight).w(0.0).min_w(0.0);
            }
            if glyph.is_some() {
                b = b.help(label.clone());
            }
            if !disabled {
                b = b.cursor(Cursor::Pointer);
            }
            if on {
                b = b
                    .fill(if l.dark { l.lift(0.16) } else { l.card })
                    .shade(l.shadow_control);
            } else if !disabled {
                b = b.hover_fill(l.wash(0.05));
            }
            rune_headless::SegmentedItem::new(val, label).selected(on).visual(b)
        }).collect::<Vec<_>>();
        rune_headless::Segmented::new(key)
            .container(bar)
            .disabled(disabled)
            .items(items)
            .on_select_tx(move |s: &mut S, i, _, tx| f(s, vals[i], tx))
            .build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wcag::wcag_contrast;
    use lointain_core::theme::Theme;

    /// In the dark a switch that is on shows its white knob, and is itself seen on the page.
    #[test]
    fn a_switch_that_is_on_is_seen_in_the_dark_in_every_colour() {
        let dark = Theme::dark_theme();
        for hex in dark.spaces.iter().map(String::as_str).chain(["#FF0000", "#FFFF00", "#000000", "#FFFFFF", "#1BA39C"]) {
            let l = Look::new(&dark, hex);
            let (knob, page) = (wcag_contrast(Color::WHITE, on_track(&l)), wcag_contrast(on_track(&l), l.background));
            assert!(knob >= 3.0 && page >= 3.0, "{hex}: the knob {knob:.2}, the track {page:.2}");
        }
    }
}
