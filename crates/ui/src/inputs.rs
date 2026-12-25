//! What a person sets: the switch, the checkbox and the segmented control, and the inks they share.

use rune::{Color, Cursor, El, Key, KeyEvent, Transition, Tx, el, icon, row, text};

use crate::{Look, color, icons, mix_oklab};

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
        let track = if self.on { active_accent(self.l) } else { self.l.wash(0.18) };
        let thumb = el().size(18.0, 18.0).radius(9.0).fill(Color::WHITE).shadow(0.0, 2.0, Color::BLACK.alpha(0.20));
        let b = el()
            .role("switch")
            .checked(self.on)
            .label(self.label)
            .focusable(!self.disabled)
            .aria_disabled(self.disabled)
            .size(38.0, 22.0)
            .shrink_by(0.0)
            .radius(11.0)
            .fill(track)
            .child(thumb.pin(Some(if self.on { 18.0 } else { 2.0 }), Some(2.0), None, None).transition(Transition::none()));
        if self.disabled { b.opacity(0.45) } else { b.press_on_return().cursor(Cursor::Pointer).on_press(f) }
    }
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
            b.fill(l.ink).child(icon(&icons::CHECK, 11.5).color(l.surface))
        } else {
            b.fill(l.surface).border(1.25, l.ink.alpha(if l.dark { 0.45 } else { 0.32 }))
        };
        if self.disabled { b.opacity(0.45) } else { b }
    }

    /// The box, which runs `f` when it is ticked or cleared: a click, Return or Space.
    pub fn press<S: 'static>(self, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let (label, on, disabled) = (self.label.clone(), self.on, self.disabled);
        let b = self.face().role("checkbox").checked(on).label(label).focusable(!disabled).aria_disabled(disabled);
        if disabled { b } else { b.press_on_return().cursor(Cursor::Pointer).on_press(f) }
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
    current: String,
    stretch: bool,
    disabled: bool,
}

impl<'a> Segmented<'a> {
    /// A segmented control with no options yet. `key` names it on the page: its segments are
    /// keyed `key-value`.
    pub fn new(l: &'a Look, key: impl Into<String>) -> Self {
        Segmented { l, key: key.into(), options: Vec::new(), current: String::new(), stretch: false, disabled: false }
    }

    /// The options, each a value and the word shown for it.
    pub fn options<T: Into<String>>(mut self, options: impl IntoIterator<Item = (&'static str, T)>) -> Self {
        self.options = options.into_iter().map(|(v, w)| (v, w.into())).collect();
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
        let Segmented { l, key, options, current, stretch, disabled } = self;
        let r = l.t.radius.control;
        let mut bar = row().role("radiogroup").focus_group().padding(2.0).gap(2.0).radius(r).fill(l.wash(0.055)).border(1.0, quiet_line(l));
        if stretch {
            bar = bar.w_full().min_w(0.0);
        }
        let vals: Vec<&'static str> = options.iter().map(|&(v, _)| v).collect();
        for (idx, (val, label)) in options.into_iter().enumerate() {
            let on = current.eq_ignore_ascii_case(val) && !disabled;
            let weight = segment_weight(&label);
            let words = text(label.clone())
                .font(l.font(if stretch { 11.0 } else { 12.0 }, if on { 600.0 } else { 500.0 }))
                .color(if on { l.ink } else { muted_fg(l) })
                .truncate();
            let mut b = row()
                .key(format!("{key}-{val}"))
                .role("radio")
                .checked(on)
                .aria_disabled(disabled)
                .focusable(!disabled)
                .focus_selected(on)
                .label(label)
                .h(26.0)
                .px(if stretch { 5.0 } else { 11.0 })
                .center()
                .radius((r - 2.0).max(4.0))
                .child(words);
            if stretch {
                // A longer word ("Medium") takes width from its shorter neighbours ("Low", "High")
                // so it never truncates.
                b = b.grow(weight).w(0.0).min_w(0.0);
            }
            if !disabled {
                let next = vals[(idx + 1) % vals.len()];
                let prev = vals[(idx + vals.len() - 1) % vals.len()];
                let (next_key, prev_key) = (format!("{key}-{next}"), format!("{key}-{prev}"));
                b = b.cursor(Cursor::Pointer).on_press(move |s: &mut S, tx: &mut Tx| f(s, val, tx)).on_key(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| {
                    let (to, at) = match ev.key {
                        Key::Right => (next, &next_key),
                        Key::Left => (prev, &prev_key),
                        _ => return false,
                    };
                    f(s, to, tx);
                    tx.focus(at.clone(), true);
                    true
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
}
