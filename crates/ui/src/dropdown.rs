//! The dropdown: one option out of many, shown when it is pressed.

use std::rc::Rc;

use rune::{Color, Cursor, El, Key, KeyEvent, Tx, el, icon, text};

use crate::behaviour::{Hit, Item, List, ListKeys, Popup};
use crate::button::Size;
use crate::field::frame;
use crate::menu::{self, MenuItem};
use crate::{Look, icons};

/// Which menu is open: none, or one. A window keeps one of these for all its dropdowns, so opening
/// one closes the other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenMenu {
    key: Option<String>,
    /// The option the keys are on, while one is open.
    keys: ListKeys,
}

impl OpenMenu {
    pub fn is(&self, key: &str) -> bool {
        self.key.as_deref() == Some(key)
    }

    pub fn open(&mut self, key: impl Into<String>) {
        *self = OpenMenu { key: Some(key.into()), keys: ListKeys::default() };
    }

    /// Closes whatever is open, and says whether anything was.
    pub fn close(&mut self) -> bool {
        self.key.take().is_some()
    }
}

/// One option: its value, the word shown for it, and what may stand around the word.
#[derive(Clone)]
pub struct Choice {
    value: String,
    words: String,
    mark: Option<Rc<dyn Fn() -> El>>,
    note: String,
}

impl Choice {
    pub fn new(value: impl Into<String>, words: impl Into<String>) -> Self {
        Choice { value: value.into(), words: words.into(), mark: None, note: String::new() }
    }

    /// A dot of this colour before the word: a Space's, or a browser's.
    pub fn dot(self, c: Color) -> Self {
        self.mark(move || dot(c))
    }

    /// Something else before the word, such as a browser's icon. It is drawn twice: in the menu
    /// and, once picked, on the dropdown.
    pub fn mark(mut self, draw: impl Fn() -> El + 'static) -> Self {
        self.mark = Some(Rc::new(draw));
        self
    }

    /// A quiet word at the end of its row in the menu.
    pub fn note(mut self, words: impl Into<String>) -> Self {
        self.note = words.into();
        self
    }
}

impl<A: Into<String>, B: Into<String>> From<(A, B)> for Choice {
    fn from((value, words): (A, B)) -> Self {
        Choice::new(value, words)
    }
}

/// A button showing the picked option, which opens a menu of them all.
pub struct Dropdown<'a> {
    l: &'a Look,
    key: String,
    label: String,
    options: Vec<Choice>,
    current: String,
    placeholder: String,
    size: Size,
    open: bool,
    within: String,
    disabled: bool,
    menu_min_w: f32,
}

impl<'a> Dropdown<'a> {
    /// A medium dropdown with no options yet. `key` names it on the page (its options are keyed
    /// `key-value`) and `label` is its name for a screen reader.
    pub fn new(l: &'a Look, key: impl Into<String>, label: impl Into<String>) -> Self {
        Dropdown { l, key: key.into(), label: label.into(), options: Vec::new(), current: String::new(), placeholder: "Choose…".into(), size: Size::Medium, open: false, within: String::new(), disabled: false, menu_min_w: 200.0 }
    }

    /// Minimum width of the floating menu card, when options carry longer names and notes.
    pub fn menu_min_w(mut self, w: f32) -> Self {
        self.menu_min_w = w;
        self
    }

    /// The options, each a value and the word shown for it. A `Choice` can add a dot and a note.
    pub fn options<T: Into<Choice>>(mut self, options: impl IntoIterator<Item = T>) -> Self {
        self.options = options.into_iter().map(Into::into).collect();
        self
    }

    /// The value of the picked option.
    pub fn current(mut self, value: impl AsRef<str>) -> Self {
        self.current = value.as_ref().to_string();
        self
    }

    /// What it says while nothing is picked.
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

    /// The window's open menu. The dropdown is open when it is the one named there.
    pub fn open(mut self, menu: &OpenMenu) -> Self {
        self.open = menu.is(&self.key);
        self
    }

    /// The key of an element its menu stays inside, such as half of a split: a web page beside it
    /// would cover the rest. The whole window otherwise.
    pub fn within(mut self, key: impl Into<String>) -> Self {
        self.within = key.into();
        self
    }

    /// Faded, and can't be opened.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The dropdown, which runs `f` with the value picked. `open` says where the caller keeps the
    /// open menu.
    pub fn pick<S: 'static>(self, open: impl for<'b> Fn(&'b mut S) -> &'b mut OpenMenu + Copy + 'static, f: impl Fn(&mut S, &str, &mut Tx) + Copy + 'static) -> El {
        let Dropdown { l, key, size, .. } = self;
        let picked = self.options.iter().position(|o| o.value == self.current);
        let now = picked.map(|i| &self.options[i]);
        let keys: Rc<[String]> = self.options.iter().map(|o| format!("{key}-{}", o.value)).collect();
        let first = picked.unwrap_or(0);

        let words = now.map_or(&self.placeholder, |o| &o.words);
        let mut b = frame(l, size)
            .key(key.clone())
            .role("combobox")
            .label(format!("{}: {words}", self.label))
            .expanded(self.open)
            .focusable(!self.disabled)
            .aria_disabled(self.disabled)
            .shrink_by(0.0);
        if let Some(mark) = now.and_then(|o| o.mark.as_ref()) {
            b = b.child(mark().shrink_by(0.0));
        }
        b = b
            .child(text(words.clone()).font(l.font(size.text(), 500.0)).color(if now.is_some() { l.foreground } else { l.muted_foreground }).truncate().min_w(0.0).grow(1.0))
            .child(icon(&icons::CHEVRON_DOWN, l.sign(12.0)).color(l.muted_foreground).shrink_by(0.0));
        if self.disabled {
            return b.opacity(0.45);
        }

        let empty = self.options.is_empty();
        let show = {
            let (key, keys) = (key.clone(), keys.clone());
            move |s: &mut S, tx: &mut Tx| {
                if empty {
                    return;
                }
                open(s).open(key.clone());
                if let Some(to) = keys.get(first) {
                    tx.focus_when_shown(to.clone(), tx.focus_visible());
                    tx.scroll_into_view(to.clone());
                }
                tx.instant();
            }
        };
        let show_by_key = show.clone();
        b = b.press_on_return().hover_fill(l.accent).cursor(Cursor::Pointer).on_press(show).on_key(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| {
            let opens = !empty && matches!(ev.key, Key::Down | Key::Up);
            if opens {
                show_by_key(s, tx);
            }
            opens
        });
        if !self.open || empty {
            return b;
        }

        let shut = move |s: &mut S, tx: &mut Tx| {
            open(s).close();
            tx.instant();
        };
        let words: Rc<[String]> = self.options.iter().map(|o| o.words.clone()).collect();
        let rows = self.options.into_iter().enumerate().map(|(i, o)| {
            let picked = o.value == self.current;
            let (keys, words, row_key, trigger, back, value) = (keys.clone(), words.clone(), keys[i].clone(), key.clone(), key.clone(), o.value);
            let spoken = if o.note.is_empty() { o.words.clone() } else { format!("{}, {}", o.words, o.note) };
            let mut r = MenuItem::new(l, o.words).keys(o.note).checked(picked);
            if let Some(mark) = o.mark {
                r = r.lead(mark().shrink_by(0.0));
            }
            r.press(move |s: &mut S, tx: &mut Tx| {
                open(s).close();
                tx.focus(trigger.clone(), tx.focus_visible());
                f(s, &value, tx);
                tx.instant();
            })
            .key(row_key)
            .role("option")
            .label(spoken)
            .checked(picked)
            .on_key(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| {
                let list = List::options(words.iter().map(|w| Item { words: w, ..Item::default() }));
                let at = &mut open(s).keys;
                at.hold(i);
                match at.press(ev, tx.clock(), &list) {
                    Hit::Moved(to) => {
                        tx.focus(keys[to].clone(), true);
                        tx.scroll_into_view(keys[to].clone());
                        true
                    }
                    // Back to the dropdown, as a menu does: the next Tab moves on from there.
                    Hit::Close if ev.key == Key::Tab => {
                        shut(s, tx);
                        tx.focus(back.clone(), true);
                        true
                    }
                    // Return, Space and Escape are the row's own and the popup's.
                    _ => false,
                }
            })
        });
        let card = menu::card(l, rows.collect(), None).role("listbox").label(self.label).min_w(self.menu_min_w).max_w(320.0).max_h(320.0);
        Popup::under(key).within(self.within).mount(b, card, shut)
    }
}

fn dot(c: Color) -> El {
    el().size(9.0, 9.0).radius(5.0).fill(c).shrink_by(0.0)
}
