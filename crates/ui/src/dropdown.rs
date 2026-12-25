//! The dropdown: one option out of many, shown when it is pressed.

use rune::{Align, Color, Cursor, El, Key, KeyEvent, OverlayTarget, ScrollSpec, Side, Transition, Tx, col, el, icon, row, text};

use crate::button::Size;
use crate::field::frame;
use crate::inputs::{active_accent, muted_fg};
use crate::{Look, icons};

/// Where a page lets menus float: the root of every window that has a dropdown is this target, so
/// a menu is never cut off by the card it opens from.
pub const MENUS: OverlayTarget = OverlayTarget::new("menus");

/// Which menu is open: none, or one. A window keeps one of these for all its dropdowns, so opening
/// one closes the other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenMenu(Option<String>);

impl OpenMenu {
    pub fn is(&self, key: &str) -> bool {
        self.0.as_deref() == Some(key)
    }

    pub fn open(&mut self, key: impl Into<String>) {
        self.0 = Some(key.into());
    }

    /// Closes whatever is open, and says whether anything was.
    pub fn close(&mut self) -> bool {
        self.0.take().is_some()
    }
}

/// One option: its value, the word shown for it, and what may stand around the word.
#[derive(Clone, Debug)]
pub struct Choice {
    value: String,
    words: String,
    dot: Option<Color>,
    note: String,
}

impl Choice {
    pub fn new(value: impl Into<String>, words: impl Into<String>) -> Self {
        Choice { value: value.into(), words: words.into(), dot: None, note: String::new() }
    }

    /// A dot of this colour before the word: a Space's, or a browser's.
    pub fn dot(mut self, c: Color) -> Self {
        self.dot = Some(c);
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
    disabled: bool,
}

impl<'a> Dropdown<'a> {
    /// A medium dropdown with no options yet. `key` names it on the page (its options are keyed
    /// `key-value`) and `label` is its name for a screen reader.
    pub fn new(l: &'a Look, key: impl Into<String>, label: impl Into<String>) -> Self {
        Dropdown { l, key: key.into(), label: label.into(), options: Vec::new(), current: String::new(), placeholder: "Choose…".into(), size: Size::Medium, open: false, disabled: false }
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

    /// Faded, and can't be opened.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The dropdown, which runs `f` with the value picked. `menu` says where the caller keeps the
    /// open menu.
    pub fn pick<S: 'static>(self, menu: impl for<'b> Fn(&'b mut S) -> &'b mut OpenMenu + Copy + 'static, f: impl Fn(&mut S, &str, &mut Tx) + Copy + 'static) -> El {
        let Dropdown { l, key, size, .. } = self;
        let now = self.options.iter().find(|o| o.value == self.current);
        let keys: Vec<String> = self.options.iter().map(|o| format!("{key}-{}", o.value)).collect();
        let first = now.map(|o| format!("{key}-{}", o.value)).or_else(|| keys.first().cloned());

        let words = now.map_or(&self.placeholder, |o| &o.words);
        let mut b = frame(l, size)
            .key(key.clone())
            .role("combobox")
            .label(format!("{}: {words}", self.label))
            .expanded(self.open)
            .focusable(!self.disabled)
            .aria_disabled(self.disabled)
            .shrink_by(0.0);
        if let Some(c) = now.and_then(|o| o.dot) {
            b = b.child(dot(c));
        }
        b = b
            .child(text(words.clone()).font(l.font(size.text(), 500.0)).color(if now.is_some() { l.ink } else { muted_fg(l) }).truncate().min_w(0.0).grow(1.0))
            .child(icon(&icons::CHEVRON_DOWN, 12.0).color(muted_fg(l)).shrink_by(0.0));
        if self.disabled {
            return b.opacity(0.45);
        }

        let show = {
            let key = key.clone();
            move |s: &mut S, tx: &mut Tx| {
                menu(s).open(key.clone());
                if let Some(first) = &first {
                    tx.focus_when_shown(first.clone(), tx.focus_visible());
                }
                tx.instant();
            }
        };
        let show_by_key = show.clone();
        b = b.press_on_return().hover_fill(l.wash(0.09)).cursor(Cursor::Pointer).on_press(show).on_key(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| {
            let opens = matches!(ev.key, Key::Down | Key::Up);
            if opens {
                show_by_key(s, tx);
            }
            opens
        });
        if !self.open {
            return b;
        }

        let mut list = col().w_full().padding(4.0).gap(1.0);
        for (i, o) in self.options.into_iter().enumerate() {
            let picked = o.value == self.current;
            let (keys, trigger, back, value) = (keys.clone(), key.clone(), key.clone(), o.value);
            let mut r = row()
                .key(keys[i].clone())
                .role("option")
                .checked(picked)
                .label(o.words.clone())
                .focusable(true)
                .press_on_return()
                .w_full()
                .h(30.0)
                .px(9.0)
                .gap(9.0)
                .center_y()
                .shrink_by(0.0)
                .radius(Size::Small.radius(l.t.radius.control))
                .hover_fill(l.wash(0.07))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut S, tx: &mut Tx| {
                    menu(s).close();
                    tx.focus(trigger.clone(), tx.focus_visible());
                    f(s, &value, tx);
                    tx.instant();
                })
                .on_key(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| {
                    let last = keys.len() - 1;
                    if ev.key == Key::Tab {
                        // Back to the dropdown, as a menu does: the next Tab moves on from there.
                        menu(s).close();
                        tx.focus(back.clone(), true);
                        tx.instant();
                        return true;
                    }
                    let to = match ev.key {
                        Key::Down => (i + 1).min(last),
                        Key::Up => i.saturating_sub(1),
                        Key::Home => 0,
                        Key::End => last,
                        _ => return false,
                    };
                    tx.focus(keys[to].clone(), true);
                    true
                });
            if let Some(c) = o.dot {
                r = r.child(dot(c));
            }
            r = r.child(text(o.words).font(l.font(12.5, if picked { 600.0 } else { 450.0 })).color(l.ink).truncate().grow(1.0).min_w(0.0));
            if !o.note.is_empty() {
                r = r.child(text(o.note).font(l.font(11.0, 450.0)).color(muted_fg(l)).shrink_by(0.0));
            }
            // The mark keeps its place in every row, so the notes line up.
            r = r.child(if picked { icon(&icons::CHECK, 13.0).color(active_accent(l)).shrink_by(0.0) } else { el().size(13.0, 13.0).shrink_by(0.0) });
            list = list.child(r);
        }
        let shadow = if l.dark { Color::BLACK.alpha(0.55) } else { crate::color("#172331").alpha(0.14) };
        let card = col()
            .key(format!("{key}-menu"))
            .role("listbox")
            .label(self.label)
            .min_w(200.0)
            .max_w(320.0)
            .max_h(320.0)
            .radius(l.t.radius.control + 3.0)
            .fill(l.surface)
            .border(1.0, if l.dark { l.line } else { l.ink.alpha(0.10) })
            .shadow(12.0, 34.0, shadow)
            .transition(Transition::none())
            .scroll(ScrollSpec::default())
            .child(list)
            .anchored_fit(key.clone(), Side::Bottom, Align::Start, 4.0)
            .focus_return(key.clone())
            .on_escape(move |s: &mut S, tx: &mut Tx| {
                menu(s).close();
                tx.instant();
            });
        // A press anywhere else only closes the menu.
        let away = el().key(format!("{key}-away")).absolute(0.0, 0.0).w_full().h_full().anchored_backdrop(key).on_press(move |s: &mut S, tx: &mut Tx| {
            menu(s).close();
            tx.instant();
        });
        b.portal(MENUS, away).portal(MENUS, card)
    }
}

fn dot(c: Color) -> El {
    el().size(9.0, 9.0).radius(5.0).fill(c).shrink_by(0.0)
}
