//! The keys of a list that floats: a menu, or the options of a dropdown.

use rune::{Key, KeyEvent};

/// Letters typed closer together than this, in seconds, are one word.
const TOGETHER: f64 = 1.0;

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
    kind: Kind,
    nested: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Menu,
    PullDown,
    Options,
}

impl<'a> List<'a> {
    fn new(kind: Kind, items: impl IntoIterator<Item = Item<'a>>) -> Self {
        List { items: items.into_iter().collect(), kind, nested: false }
    }

    /// A menu that has the focus, such as a right-click menu. The arrows and Tab go round, Right
    /// goes into a line's own menu, Left goes out, and Return with nothing held picks the first
    /// line.
    pub fn menu(items: impl IntoIterator<Item = Item<'a>>) -> Self {
        List::new(Kind::Menu, items)
    }

    /// A menu that opens beside a button, which may keep the focus: the arrows and Tab go round,
    /// and Return with nothing held is still the button's.
    pub fn pull_down(items: impl IntoIterator<Item = Item<'a>>) -> Self {
        List::new(Kind::PullDown, items)
    }

    /// The options of a field: the arrows stop at the ends, and Tab closes them.
    pub fn options(items: impl IntoIterator<Item = Item<'a>>) -> Self {
        List::new(Kind::Options, items)
    }

    /// A menu another one led to: Escape and Left go back to that one.
    pub fn nested(mut self, nested: bool) -> Self {
        self.nested = nested;
        self
    }

    fn on(&self, i: usize) -> bool {
        self.items.get(i).is_some_and(|item| !item.disabled)
    }

    fn first(&self) -> Option<usize> {
        (0..self.items.len()).find(|&i| self.on(i))
    }

    fn last(&self) -> Option<usize> {
        (0..self.items.len()).rfind(|&i| self.on(i))
    }

    /// The next line that can be picked after `held`, or before it.
    fn step(&self, held: Option<usize>, down: bool) -> Option<usize> {
        let round = if down { self.first() } else { self.last() };
        let Some(at) = held else { return round };
        let next = if down { (at + 1..self.items.len()).find(|&i| self.on(i)) } else { (0..at.min(self.items.len())).rfind(|&i| self.on(i)) };
        // Past an end a menu goes round, and a field's options stay where they are.
        next.or(if self.kind == Kind::Options { held } else { round })
    }

    /// The next line that starts with `typed`, from `held` on. One letter again and again goes
    /// through every line that starts with it.
    fn find(&self, typed: &str, held: Option<usize>) -> Option<usize> {
        let n = self.items.len();
        let first = typed.chars().next()?;
        let same = typed.chars().all(|c| c == first);
        let look = if same { &typed[..first.len_utf8()] } else { typed };
        let from = held.map_or(0, |i| i + usize::from(same));
        (0..n).map(|k| (from + k) % n).find(|&i| self.on(i) && self.items[i].words.to_lowercase().starts_with(look))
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

/// The line the keys or the mouse are on, and the letters typed to find one. The caller keeps it for
/// as long as the list is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListKeys {
    held: Option<usize>,
    typed: String,
    typed_at: f64,
    /// Where the mouse was last seen over a line.
    mouse: Option<[f32; 2]>,
}

impl ListKeys {
    /// The keys on line `i` to start with.
    pub fn on(i: usize) -> Self {
        ListKeys { held: Some(i), ..ListKeys::default() }
    }

    /// The line the keys, or the mouse, are on.
    pub fn held(&self) -> Option<usize> {
        self.held
    }

    /// Puts them on line `i`, where the focus has gone. True when that is news.
    pub fn hold(&mut self, i: usize) -> bool {
        let news = self.held != Some(i);
        if news {
            (self.held, self.typed) = (Some(i), String::new());
        }
        news
    }

    /// The mouse is over line `i`, at `pos` in the window: they go there with it. A mouse that has
    /// not moved takes nothing from the keys, when it is the list that moved under it. True when
    /// that is news.
    pub fn point(&mut self, i: usize, pos: [f32; 2]) -> bool {
        let moved = self.mouse != Some(pos);
        self.mouse = Some(pos);
        moved && self.hold(i)
    }

    /// What `ev` means in `list`. `clock` is the time, in seconds.
    pub fn press(&mut self, ev: &KeyEvent, clock: f64, list: &List) -> Hit {
        let command = ev.mods.cmd || ev.mods.alt || ev.mods.ctrl;
        let plain = !command && !ev.mods.shift;
        let menu = list.kind == Kind::Menu;
        let held = self.held.filter(|&i| list.on(i));
        let pick = held.or_else(|| list.first().filter(|_| menu)).map_or(Hit::Nothing, Hit::Pick);
        let out = if list.nested { Hit::Back } else { Hit::Close };
        if let Key::Text(t) = &ev.key
            && !command
            && !t.trim().is_empty()
        {
            if clock - self.typed_at > TOGETHER {
                self.typed.clear();
            }
            self.typed.push_str(&t.to_lowercase());
            self.typed_at = clock;
            return self.go(list.find(&self.typed, held));
        }
        // A space that goes on with a word being typed is part of it: "Last 7 days".
        if matches!(&ev.key, Key::Text(t) if t == " ") && plain && !self.typed.is_empty() && clock - self.typed_at <= TOGETHER {
            let more = format!("{} ", self.typed);
            if let Some(i) = list.find(&more, held) {
                self.typed = more;
                return self.go(Some(i));
            }
        }
        self.typed.clear();
        match &ev.key {
            Key::Escape => out,
            Key::Left if menu && plain => out,
            Key::Right if menu && plain => held.filter(|&i| list.items[i].submenu).map_or(Hit::Nothing, Hit::Into),
            Key::Enter => pick,
            Key::Text(t) if t == " " && plain => pick,
            Key::Tab if list.kind == Kind::Options => Hit::Close,
            Key::Tab => self.go(list.step(held, !ev.mods.shift)),
            Key::Down => self.go(list.step(held, true)),
            Key::Up => self.go(list.step(held, false)),
            Key::Home => self.go(list.first()),
            Key::End => self.go(list.last()),
            _ => Hit::Nothing,
        }
    }

    fn go(&mut self, to: Option<usize>) -> Hit {
        let Some(i) = to else { return Hit::Nothing };
        self.held = Some(i);
        Hit::Moved(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn ev(key: Key) -> KeyEvent {
        KeyEvent { key, mods: Mods::default() }
    }

    fn items(off: &[bool]) -> Vec<Item<'static>> {
        off.iter().map(|&disabled| Item { disabled, ..Item::default() }).collect()
    }

    /// Every list of up to six lines with every pattern of disabled ones, and every line the keys
    /// may be on.
    fn every_list(mut check: impl FnMut(&[bool], Option<usize>)) {
        for n in 0..=6usize {
            for bits in 0..1u32 << n {
                let off: Vec<bool> = (0..n).map(|i| bits >> i & 1 == 1).collect();
                check(&off, None);
                (0..n).filter(|&i| !off[i]).for_each(|i| check(&off, Some(i)));
            }
        }
    }

    fn at(held: Option<usize>) -> ListKeys {
        held.map_or_else(ListKeys::default, ListKeys::on)
    }

    /// What the tab and page menus each did before they shared this: over the lines that can be
    /// picked, round at the ends, and from an end when none is held.
    fn old_menu(off: &[bool], held: Option<usize>, dir: isize) -> Option<usize> {
        let on: Vec<usize> = (0..off.len()).filter(|&i| !off[i]).collect();
        if on.is_empty() {
            return None;
        }
        let Some(held) = held else { return Some(if dir > 0 { on[0] } else { on[on.len() - 1] }) };
        let pos = on.iter().position(|&i| i == held).unwrap() as isize;
        Some(on[(pos + dir).rem_euclid(on.len() as isize) as usize])
    }

    #[test]
    fn a_menu_steps_as_each_of_the_old_ones_did() {
        let mut seen = 0;
        every_list(|off, held| {
            for (key, dir) in [(Key::Down, 1), (Key::Up, -1), (Key::Tab, 1)] {
                let expect = old_menu(off, held, dir).map_or(Hit::Nothing, Hit::Moved);
                for list in [List::menu(items(off)), List::pull_down(items(off))] {
                    assert_eq!(at(held).press(&ev(key.clone()), 0.0, &list), expect, "{key:?} from {held:?} in {off:?}");
                    seen += 1;
                }
            }
        });
        assert!(seen > 2000, "{seen}");
    }

    #[test]
    fn options_stop_at_the_ends_as_the_old_dropdown_did() {
        for n in 1..=6 {
            let off = vec![false; n];
            for i in 0..n {
                for (key, to) in [(Key::Down, (i + 1).min(n - 1)), (Key::Up, i.saturating_sub(1)), (Key::Home, 0), (Key::End, n - 1)] {
                    assert_eq!(ListKeys::on(i).press(&ev(key), 0.0, &List::options(items(&off))), Hit::Moved(to));
                }
            }
        }
        assert_eq!(ListKeys::on(0).press(&ev(Key::Tab), 0.0, &List::options(items(&[false, false]))), Hit::Close);
    }

    #[test]
    fn the_keys_are_never_on_a_disabled_line_and_never_pick_one() {
        every_list(|off, held| {
            for key in [Key::Down, Key::Up, Key::Home, Key::End, Key::Tab, Key::Enter, Key::Text(" ".into())] {
                for list in [List::menu(items(off)), List::pull_down(items(off)), List::options(items(off))] {
                    let mut keys = at(held);
                    match keys.press(&ev(key.clone()), 0.0, &list) {
                        Hit::Moved(i) => assert!(!off[i] && keys.held() == Some(i)),
                        Hit::Pick(i) => assert!(!off[i]),
                        _ => assert_eq!(keys.held(), held),
                    }
                }
            }
        });
        // One that was disabled after the keys came to it is not picked either.
        assert_eq!(ListKeys::on(1).press(&ev(Key::Enter), 0.0, &List::pull_down(items(&[false, true]))), Hit::Nothing);
    }

    #[test]
    fn return_with_nothing_held_picks_the_first_of_a_menu_only() {
        let off = [true, false, false];
        assert_eq!(ListKeys::default().press(&ev(Key::Enter), 0.0, &List::menu(items(&off))), Hit::Pick(1));
        assert_eq!(ListKeys::default().press(&ev(Key::Enter), 0.0, &List::pull_down(items(&off))), Hit::Nothing);
        assert_eq!(ListKeys::default().press(&ev(Key::Enter), 0.0, &List::options(items(&off))), Hit::Nothing);
    }

    #[test]
    fn escape_and_left_leave_one_level_at_a_time() {
        let menu = || List::menu([Item { submenu: true, ..Item::default() }, Item::default()]);
        for key in [Key::Escape, Key::Left] {
            assert_eq!(ListKeys::on(0).press(&ev(key.clone()), 0.0, &menu().nested(true)), Hit::Back);
            assert_eq!(ListKeys::on(0).press(&ev(key), 0.0, &menu()), Hit::Close);
        }
        assert_eq!(ListKeys::on(0).press(&ev(Key::Right), 0.0, &menu()), Hit::Into(0));
        assert_eq!(ListKeys::on(1).press(&ev(Key::Right), 0.0, &menu()), Hit::Nothing);
        // Left and Right are a right-click menu's only.
        assert_eq!(ListKeys::on(0).press(&ev(Key::Left), 0.0, &List::pull_down(items(&[false]))), Hit::Nothing);
    }

    #[test]
    fn letters_find_a_line() {
        let words = ["Last 24 hours", "Last 7 days", "Most visited", "Émile", "Mute"];
        let list = || List::menu(words.map(|words| Item { words, disabled: words == "Mute", ..Item::default() }));
        let typed = |keys: &mut ListKeys, what: &str, clock: f64| what.chars().map(|c| keys.press(&ev(Key::Text(c.to_string())), clock, &list())).last().unwrap();
        // One letter again goes on to the next that starts with it, and round.
        let mut keys = ListKeys::default();
        assert_eq!([0.0, 0.2, 0.4].map(|t| typed(&mut keys, "l", t)), [Hit::Moved(0), Hit::Moved(1), Hit::Moved(0)]);
        // Several close together are one word, with its spaces.
        assert_eq!(typed(&mut ListKeys::default(), "last 7", 0.0), Hit::Moved(1));
        assert_eq!(typed(&mut ListKeys::default(), "é", 0.0), Hit::Moved(3));
        // After a pause a new word starts.
        let mut keys = ListKeys::default();
        assert_eq!((typed(&mut keys, "l", 0.0), typed(&mut keys, "m", 2.0)), (Hit::Moved(0), Hit::Moved(2)));
        // A disabled line is not found, and what finds nothing moves nothing.
        assert_eq!((typed(&mut keys, "mu", 9.0), typed(&mut keys, "zz", 20.0), keys.held()), (Hit::Nothing, Hit::Nothing, Some(2)));
        // A space that goes on with no word picks, as it always did.
        assert_eq!((typed(&mut keys, "m", 30.0), typed(&mut keys, " ", 30.1)), (Hit::Moved(2), Hit::Pick(2)));
        // With ⌘ held it is a shortcut, not a letter.
        let cmd = KeyEvent { key: Key::Text("l".into()), mods: Mods { cmd: true, ..Mods::default() } };
        assert_eq!(ListKeys::default().press(&cmd, 0.0, &list()), Hit::Nothing);
    }

    #[test]
    fn a_mouse_that_has_not_moved_takes_nothing_from_the_keys() {
        let mut keys = ListKeys::default();
        assert!(keys.point(2, [10.0, 10.0]));
        keys.hold(0);
        assert!(!keys.point(2, [10.0, 10.0]) && keys.held() == Some(0), "the list scrolled under it");
        assert!(keys.point(2, [10.0, 11.0]) && keys.held() == Some(2));
    }
}
