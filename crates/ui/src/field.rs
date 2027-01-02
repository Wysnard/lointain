//! Text inputs: [`Field`] for a single line at the same sizes as the buttons beside it, and
//! [`TextArea`] for a few lines that grow and scroll.

use rune::{Align, Cursor, El, Family, Icon, Key, KeyEvent, TextEdit, Tx, auto_grow, icon, row, text_input};
use rune_headless::TextField;

use crate::Look;
use crate::button::Size;

type Run<S> = Box<dyn Fn(&mut S, &mut Tx)>;
type OnKey<S> = Box<dyn Fn(&mut S, &KeyEvent, &mut Tx) -> bool>;

/// The box a field and a dropdown share: a faint fill and a hairline, at a button's height.
pub(crate) fn frame(l: &Look, size: Size) -> El {
    edges(l, size).h(l.tall(size.height()))
}

/// The same with the height left to what is in it.
fn edges(l: &Look, size: Size) -> El {
    row()
        .px(size.pad() - 2.0)
        .gap(7.0)
        .center_y()
        .radius(size.radius(l.t.radius.control))
        .fill(l.muted)
        .border(1.0, l.border)
}

/// Shared outer box styling for [`Field`] and [`TextArea`]: error border, focus-within ring,
/// `role="textbox"` container routing, and disabled opacity.
fn finish_box(mut b: El, l: &Look, error: bool, disabled: bool) -> El {
    let edge = if error { l.danger_ink } else { l.ring };
    if error {
        b = b.border(1.0, edge);
    }
    if !disabled {
        b = b.cursor(Cursor::Text);
    }
    // The box lights, not the line of text inside it, and never for a button after the text.
    b = TextField::textbox_container(b.focus_within_ring(1.5, -1.0, edge));
    if disabled { b.opacity(0.5) } else { b }
}

/// How many lines an editor takes: in one of several, Return starts a new line.
#[derive(Clone, Copy, PartialEq)]
enum Lines {
    One,
    Several,
}

/// Shared inner text editor configuration for [`Field`] and [`TextArea`], built on
/// [`rune_headless::TextField`].
#[allow(clippy::too_many_arguments)]
fn build_input<S: 'static>(
    l: &Look,
    value: &TextEdit,
    style: rune::TextStyle,
    key: String,
    label: String,
    placeholder: String,
    lines: Lines,
    error: bool,
    disabled: bool,
    autofocus: bool,
    change: Option<Run<S>>,
    enter: Option<Run<S>>,
    keys: Option<OnKey<S>>,
    f: impl for<'b> Fn(&'b mut S) -> &'b mut TextEdit + 'static,
) -> El {
    let multiline = lines == Lines::Several;
    let raw = text_input(value, style)
        .color(l.foreground)
        .caret(l.primary, l.caret_trail())
        .min_w(0.0)
        .focus_ring(0.0, 0.0, rune::Color::TRANSPARENT);
    let mut field = TextField::wrap(raw)
        .key(key)
        .multiline(multiline)
        .label(label)
        .placeholder(placeholder, l.muted_foreground)
        .disabled(disabled)
        .on_edit(f);
    if multiline {
        field = field.return_inserts_newline(true);
    }
    if error {
        field = field.invalid(true);
    }
    if let Some(change) = change {
        field = field.on_change(move |s: &mut S, tx: &mut Tx| change(s, tx));
    }
    if enter.is_some() || keys.is_some() {
        field = field.on_key(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| {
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
    let input = field.build();
    if !disabled && autofocus { input.autofocus() } else { input }
}

/// One line of text to type into. The caller keeps what is typed (a `TextEdit`) and gives the
/// field its width. For several lines, use [`TextArea`].
pub struct Field<'a, S> {
    l: &'a Look,
    key: String,
    label: String,
    value: &'a TextEdit,
    placeholder: String,
    size: Size,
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
        Field { l, key: key.into(), label: label.into(), value, placeholder: String::new(), size: Size::Medium, lead: None, mono: false, error: false, disabled: false, autofocus: false, enter: None, change: None, keys: None }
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
        let input = build_input(l, self.value, style, self.key, self.label, self.placeholder, Lines::One, self.error, self.disabled, self.autofocus, self.change, self.enter, self.keys, f)
            .grow(1.0)
            .align_y(Align::Center)
            .h(l.tall(size.height()) - 4.0);
        let mut b = frame(l, size).min_w(0.0);
        if let Some(g) = self.lead {
            b = b.child(icon(g, l.sign(size.icon())).color(l.muted_foreground).shrink_by(0.0));
        }
        finish_box(b.child(input), l, self.error, self.disabled)
    }
}

/// Several lines of text to type into, wrapped. It grows with what is typed to twice its starting
/// lines, then scrolls. Return starts a new line.
pub struct TextArea<'a, S> {
    l: &'a Look,
    key: String,
    label: String,
    value: &'a TextEdit,
    placeholder: String,
    lines: usize,
    error: bool,
    disabled: bool,
    autofocus: bool,
    change: Option<Run<S>>,
    keys: Option<OnKey<S>>,
}

impl<'a, S: 'static> TextArea<'a, S> {
    /// A text area showing `value`, three lines tall to start. `key` names it on the page and
    /// `label` is its name for a screen reader.
    pub fn new(l: &'a Look, key: impl Into<String>, label: impl Into<String>, value: &'a TextEdit) -> Self {
        TextArea { l, key: key.into(), label: label.into(), value, placeholder: String::new(), lines: 3, error: false, disabled: false, autofocus: false, change: None, keys: None }
    }

    /// An example or a hint, shown while the area is empty.
    pub fn placeholder(mut self, words: impl Into<String>) -> Self {
        self.placeholder = words.into();
        self
    }

    /// How many lines tall it starts. It grows to twice that, then scrolls.
    pub fn lines(mut self, n: usize) -> Self {
        self.lines = n.max(1);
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

    /// Runs after each change to the text.
    pub fn on_change(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.change = Some(Box::new(f));
        self
    }

    /// Sees each key before the area does. Return `true` to keep it from the area.
    pub fn on_key(mut self, f: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static) -> Self {
        self.keys = Some(Box::new(f));
        self
    }

    /// The text area. `f` says where the caller keeps the text.
    pub fn edit(self, f: impl for<'b> Fn(&'b mut S) -> &'b mut TextEdit + 'static) -> El {
        let size = Size::Medium;
        let line = (self.l.points(size.text()) * 1.45).round();
        let style = self.l.font(size.text(), 450.0).lh(line);
        let input = build_input(self.l, self.value, style, self.key, self.label, self.placeholder, Lines::Several, self.error, self.disabled, self.autofocus, self.change, None, self.keys, f)
            .align_y(Align::Start)
            .grow(0.0)
            .w_full();
        let b = edges(self.l, size).py(7.0).min_w(0.0).child(auto_grow(input, self.lines, self.lines * 2).grow(1.0).min_w(0.0).self_stretch());
        finish_box(b, self.l, self.error, self.disabled)
    }
}
