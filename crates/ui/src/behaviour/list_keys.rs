//! The keys of a list that floats: a menu, or the options of a dropdown.

use rune::{Key, KeyEvent};
use rune_headless::RovingFocus;
use rune_headless::list_nav::NavStep;

/// One line of a list, as far as the keys care.
#[derive(Clone, Copy, Debug, Default)]
pub struct Item<'a> {
    /// What it says, which is what letters look for.
    pub words: &'a str,
    /// It can't be picked, and the keys step over it.
    pub disabled: bool,
    /// It leads to more lines: Right goes in.
    pub submenu: bool,
}

/// A list the keys can move in.
#[derive(Clone, Debug)]
pub struct List<'a> {
    items: Vec<Item<'a>>,
    menu: bool,
    nested: bool,
    first_counts: bool,
}

impl<'a> List<'a> {
    /// A menu: the arrows and Tab go round, and Return with nothing held picks the first line.
    pub fn menu(items: impl IntoIterator<Item = Item<'a>>) -> Self {
        List { items: items.into_iter().collect(), menu: true, nested: false, first_counts: true }
    }

    /// The options of a field: the arrows stop at the ends, and Tab leaves for what comes next.
    pub fn options(items: impl IntoIterator<Item = Item<'a>>) -> Self {
        List { menu: false, first_counts: false, ..List::menu(items) }
    }

    /// A menu another one led to: Escape and Left go back to that one.
    pub fn nested(mut self, nested: bool) -> Self {
        self.nested = nested;
        self
    }

    /// Return picks only a line the keys or the mouse are on. For a menu that opens beside a
    /// button which keeps the focus: Return there is still the button's.
    pub fn held_only(mut self) -> Self {
        self.first_counts = false;
        self
    }
}

/// What a key means in a list. What happens then is the caller's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    /// The keys are on this line now.
    Moved(usize),
    /// This line is picked.
    Pick(usize),
    /// Into the lines this one leads to.
    Into(usize),
    /// Back to the menu before this one.
    Back,
    /// The list closes, and the focus goes back to what opened it.
    Close,
    /// The key means nothing here.
    Nothing,
}

/// The line the keys are on, and the letters typed to find one. The caller keeps it for as long as
/// the list is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListKeys(RovingFocus);

impl ListKeys {
    /// The keys on line `i` to start with.
    pub fn on(i: usize) -> Self {
        ListKeys(RovingFocus::new().active(Some(i)))
    }

    /// The line the keys, or the mouse, are on.
    pub fn held(&self) -> Option<usize> {
        self.0.current()
    }

    /// Puts them on line `i`: the mouse has moved there, or the focus has. True when that is news.
    pub fn hold(&mut self, i: usize) -> bool {
        let news = self.held() != Some(i);
        if news {
            self.0.set_active(Some(i));
        }
        news
    }

    /// What `ev` means in `list`. `clock` is the time, in seconds: letters typed close together are
    /// one word.
    pub fn press(&mut self, ev: &KeyEvent, clock: f64, list: &List) -> Hit {
        let items = &list.items;
        let off = |i: usize| items[i].disabled;
        let plain = !(ev.mods.cmd || ev.mods.alt || ev.mods.ctrl || ev.mods.shift);
        let held = self.held().filter(|&i| i < items.len() && !off(i));
        let out = if list.nested { Hit::Back } else { Hit::Close };
        let step = match &ev.key {
            Key::Escape => return out,
            Key::Left if plain && list.menu => return out,
            Key::Right if plain && list.menu => return held.filter(|&i| items[i].submenu).map_or(Hit::Nothing, Hit::Into),
            Key::Enter => return self.pick(held, list),
            Key::Text(t) if t == " " => return if plain { self.pick(held, list) } else { Hit::Nothing },
            Key::Text(t) if !(ev.mods.cmd || ev.mods.alt || ev.mods.ctrl) => {
                return self.0.type_ahead(t, clock, items.len(), |i| items[i].words, off).map_or(Hit::Nothing, Hit::Moved);
            }
            Key::Tab if !list.menu => return Hit::Close,
            Key::Tab if ev.mods.shift => NavStep::Up,
            Key::Tab | Key::Down => NavStep::Down,
            Key::Up => NavStep::Up,
            Key::Home => NavStep::Home,
            Key::End => NavStep::End,
            _ => return Hit::Nothing,
        };
        // Past an end a menu goes round; a field's options stay where they are.
        self.0 = std::mem::take(&mut self.0).wrap(list.menu);
        self.0.step(step, items.len(), off).map_or(Hit::Nothing, Hit::Moved)
    }

    fn pick(&mut self, held: Option<usize>, list: &List) -> Hit {
        let first = || list.items.iter().position(|i| !i.disabled).filter(|_| list.first_counts);
        held.or_else(first).map_or(Hit::Nothing, Hit::Pick)
    }
}
