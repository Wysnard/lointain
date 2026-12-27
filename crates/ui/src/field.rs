//! The text field: what a person types into, one line in the same two sizes as the buttons beside it,
//! or a few lines.

use rune::{Align, Cursor, El, Family, Icon, Key, KeyEvent, TextEdit, Tx, auto_grow, icon, row, text_input};

use crate::Look;
use crate::button::{Size, danger_ink};
use crate::inputs::{active_accent, muted_fg};

type Run<S> = Box<dyn Fn(&mut S, &mut Tx)>;
type OnKey<S> = Box<dyn Fn(&mut S, &KeyEvent, &mut Tx) -> bool>;

/// The box a field and a dropdown share: a faint fill and a hairline, at a button's height.
pub(crate) fn frame(l: &Look, size: Size) -> El {
    edges(l, size).h(size.height())
}

/// The same with the height left to what is in it.
fn edges(l: &Look, size: Size) -> El {
    row()
        .px(size.pad() - 2.0)
        .gap(7.0)
        .center_y()
        .radius(size.radius(l.t.radius.control))
        .fill(l.wash(0.04))
        .border(1.0, if l.dark { l.line } else { l.ink.alpha(0.10) })
}

/// Text to type into: one line, or a few ([`Field::lines`]). The caller keeps what is typed (a `TextEdit`) and gives the
/// field its width.
pub struct Field<'a, S> {
    l: &'a Look,
    key: String,
    label: String,
    value: &'a TextEdit,
    placeholder: String,
    size: Size,
    lines: usize,
    lead: Option<&'static Icon>,
    mono: bool,
    error: bool,
    disabled: bool,
    autofocus: bool,
    enter: Option<Run<S>>,
    change: Option<Run<S>>,
    keys: Option<OnKey<S>>,
}

impl<'a, S: 'static> Field<'a, S> {
    /// A medium field showing `value`. `key` names it on the page and `label` is its name for a
    /// screen reader.
    pub fn new(l: &'a Look, key: impl Into<String>, label: impl Into<String>, value: &'a TextEdit) -> Self {
        Field { l, key: key.into(), label: label.into(), value, placeholder: String::new(), size: Size::Medium, lines: 1, lead: None, mono: false, error: false, disabled: false, autofocus: false, enter: None, change: None, keys: None }
    }

    /// An example or a hint, shown while the field is empty.
    pub fn placeholder(mut self, words: impl Into<String>) -> Self {
        self.placeholder = words.into();
        self
    }

    /// Its height, and the size of its text: the same as a button's.
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// The small size.
    pub fn small(self) -> Self {
        self.size(Size::Small)
    }

    /// Room for `n` lines, wrapped. It grows with what is typed to twice that, then scrolls. Return
    /// starts a new line.
    pub fn lines(mut self, n: usize) -> Self {
        self.lines = n.max(1);
        self
    }

    /// An icon before the text.
    pub fn icon(mut self, glyph: &'static Icon) -> Self {
        self.lead = Some(glyph);
        self
    }

    /// Letters of one width, for codes and colours.
    pub fn mono(mut self, mono: bool) -> Self {
        self.mono = mono;
        self
    }

    /// Red outline, when what was typed can't be used. Say why in words beside it.
    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    /// Faded, and can't be typed in.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Takes the keys when it appears.
    pub fn autofocus(mut self, autofocus: bool) -> Self {
        self.autofocus = autofocus;
        self
    }

    /// Runs when Return is pressed.
    pub fn on_enter(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.enter = Some(Box::new(f));
        self
    }

    /// Runs after each change to the text.
    pub fn on_change(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.change = Some(Box::new(f));
        self
    }

    /// Sees each key before the field does. Return `true` to keep it from the field.
    pub fn on_key(mut self, f: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static) -> Self {
        self.keys = Some(Box::new(f));
        self
    }

    /// The field. `f` says where the caller keeps the text. A `.child` added to it stands after the
    /// text, such as a small icon button that clears it.
    pub fn edit(self, f: impl for<'b> Fn(&'b mut S) -> &'b mut TextEdit + 'static) -> El {
        let Field { l, size, .. } = self;
        let mut style = l.font(size.text(), 450.0);
        if self.mono {
            style = style.family(Family::SystemMono);
        }
        let tall = self.lines > 1;
        let line = (size.text() * 1.45).round();
        let mut input = text_input(self.value, if tall { style.lh(line) } else { style }).key(self.key.clone());
        if !tall {
            input = input.single_line();
        }
        input = input
            .label(self.label)
            .placeholder(self.placeholder, muted_fg(l))
            .color(l.ink)
            .caret(l.accent, l.accent.alpha(0.3))
            .grow(1.0)
            .min_w(0.0)
            .align_y(if tall { Align::Start } else { Align::Center });
        // A click anywhere in the box is one on its text, not only where there is some: the empty
        // lines, the edges and the icon too. (A button after the text keeps its own.)
        let side = size.pad() - 2.0;
        if !tall {
            let before = side + self.lead.map_or(0.0, |_| size.icon() + 7.0);
            input = input.h(size.height() - 4.0).hit_slop_edges(2.0, side, 2.0, before);
        }
        let mut b = if tall { edges(l, size).py(7.0) } else { frame(l, size) }.min_w(0.0);
        if tall && !self.disabled {
            // Its text is only as tall as its lines, and scrolls in a box that would cut a wider target.
            let key = self.key.clone();
            b = b.cursor(Cursor::Text).focusable(false).on_press(move |_: &mut S, tx: &mut Tx| tx.focus(key.clone(), false));
        }
        if self.disabled {
            input = input.read_only(true).focusable(false).aria_disabled(true);
        } else {
            input = input.on_edit(f);
            if self.autofocus {
                input = input.autofocus();
            }
            if let Some(change) = self.change {
                input = input.on_input_change(move |s: &mut S, tx: &mut Tx| change(s, tx));
            }
            let (enter, keys) = (self.enter, self.keys);
            if enter.is_some() || keys.is_some() {
                input = input.on_input_key(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| {
                    if keys.as_ref().is_some_and(|k| k(s, ev, tx)) {
                        return true;
                    }
                    match &enter {
                        Some(enter) if ev.key == Key::Enter => {
                            enter(s, tx);
                            true
                        }
                        _ => false,
                    }
                });
            }
        }
        let edge = if self.error { danger_ink(l) } else { active_accent(l) };
        if self.error {
            b = b.border(1.0, edge.alpha(0.55));
        }
        // The box lights, not the line of text inside it, and never for a button after the text.
        b = b.focus_within_ring(1.5, -1.0, edge.alpha(0.8));
        if let Some(g) = self.lead {
            b = b.child(icon(g, size.icon()).color(muted_fg(l)).shrink_by(0.0));
        }
        input = input.focus_ring(0.0, 0.0, rune::Color::TRANSPARENT);
        b = b.child(if tall { auto_grow(input.return_inserts_newline(true).grow(0.0).w_full(), self.lines, self.lines * 2).grow(1.0).min_w(0.0).self_stretch() } else { input });
        if self.disabled { b.opacity(0.5) } else { b }
    }
}
