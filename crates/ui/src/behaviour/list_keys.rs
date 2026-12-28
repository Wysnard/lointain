//! The keys of a list that floats: a menu, or the options of a dropdown.

use rune::{Key, KeyEvent};
use rune_headless::RovingFocus;
use rune_headless::list_nav::{NavStep, TypeAhead, type_select};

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
    glanced: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Menu,
    PullDown,
    Options,
}

impl<'a> List<'a> {
    fn new(kind: Kind, items: impl IntoIterator<Item = Item<'a>>) -> Self {
        List { items: items.into_iter().collect(), kind, nested: false, glanced: false }
    }

    /// A menu that has the focus, such as a right-click menu. The arrows and Tab go round, Right
    /// goes into a line's own menu, Left goes out, and Return picks the first line when the keys are
    /// on none.
    pub fn menu(items: impl IntoIterator<Item = Item<'a>>) -> Self {
        List::new(Kind::Menu, items)
    }

    /// A menu that opens beside a button, which may keep the focus: the arrows and Tab go round,
    /// and Return is still the button's until the keys are on a line.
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

    /// It opened by itself, under the mouse, and nobody has taken a key to it yet: letters, Tab, Home
    /// and End are still for whatever has the focus.
    pub fn glanced(mut self, glanced: bool) -> Self {
        self.glanced = glanced;
        self
    }

    /// The first line that can be picked.
    pub fn first(&self) -> Option<usize> {
        RovingFocus::first_enabled(self.items.len(), |i| self.off(i))
    }

    /// Line `i`.
    pub fn item(&self, i: usize) -> Option<Item<'a>> {
        self.items.get(i).copied()
    }

    fn off(&self, i: usize) -> bool {
        self.items.get(i).is_none_or(|item| item.disabled)
    }

    /// The next line that starts with `typed`, from `held` on. One letter again and again goes
    /// through every line that starts with it. A line that can't be picked says nothing here.
    fn find(&self, typed: &str, held: Option<usize>) -> Option<usize> {
        type_select(typed, held, self.items.len(), |i| if self.off(i) { "" } else { self.items[i].words })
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
    at: RovingFocus,
    typed: TypeAhead,
    /// Where the mouse was last seen over a line.
    mouse: Option<[f32; 2]>,
}

/// ⌘, ⌥ or ⌃ is held with it.
pub fn is_chord(ev: &KeyEvent) -> bool {
    ev.mods.cmd || ev.mods.alt || ev.mods.ctrl
}

impl ListKeys {
    /// The keys on line `i` to start with.
    pub fn on(i: usize) -> Self {
        ListKeys { at: RovingFocus::new().active(Some(i)), ..ListKeys::default() }
    }

    /// The line the keys, or the mouse, are on.
    pub fn held(&self) -> Option<usize> {
        self.at.current()
    }

    /// Puts them on line `i`, where the focus has gone. True when that is news.
    pub fn hold(&mut self, i: usize) -> bool {
        let news = self.held() != Some(i);
        if news {
            self.at.set_active(Some(i));
            self.typed.reset();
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

    /// The mouse is over something in the list that is no plain line, at `pos` in the window: no line
    /// is lit under it. One that has not moved takes nothing from the keys. True when that is news.
    pub fn leave(&mut self, pos: [f32; 2]) -> bool {
        let moved = self.mouse != Some(pos);
        self.mouse = Some(pos);
        let news = moved && self.held().is_some();
        if news {
            self.at = RovingFocus::new();
            self.typed.reset();
        }
        news
    }

    /// What `ev` means in `list`. `clock` is the time, in seconds: letters typed close together are
    /// one word. A key with a name, such as Down or Escape, means the same with ⌘, ⌥ or ⌃ held, as
    /// when a menu was opened with ⌃ and a click; a letter is then a shortcut and not typed. A list
    /// that leaves more of them to the window asks `is_chord` first.
    pub fn press(&mut self, ev: &KeyEvent, clock: f64, list: &List) -> Hit {
        let chord = is_chord(ev);
        if list.glanced && (matches!(&ev.key, Key::Text(t) if t != " ") || matches!(ev.key, Key::Tab | Key::Home | Key::End)) {
            return Hit::Nothing;
        }
        let menu = list.kind == Kind::Menu;
        let held = self.held().filter(|&i| !list.off(i));
        if let Key::Text(t) = &ev.key
            && !chord
        {
            // A space starts no word, but goes on with one: "Last 7 days".
            let word = !t.trim().is_empty();
            let mut typed = self.typed.clone();
            let so_far = if word || typed != TypeAhead::Idle { typed.step(t, clock) } else { String::new() };
            let found = if so_far.is_empty() { None } else { list.find(&so_far, held) };
            // In the middle of words no line starts with, it is not Return either.
            let missed = !so_far.trim().is_empty() && list.find(so_far.trim_end(), held).is_none();
            if word || found.is_some() || missed {
                self.typed = typed;
                return self.go(found);
            }
        }
        self.typed.reset();
        let out = if list.nested { Hit::Back } else { Hit::Close };
        let step = match &ev.key {
            Key::Escape => return out,
            Key::Left if menu => return out,
            Key::Right if menu => return held.filter(|&i| list.items[i].submenu).map_or(Hit::Nothing, Hit::Into),
            Key::Enter => return self.pick(held, list),
            Key::Text(t) if t == " " => return self.pick(held, list),
            Key::Tab if list.kind == Kind::Options => return Hit::Close,
            Key::Tab if ev.mods.shift => NavStep::Up,
            Key::Tab | Key::Down => NavStep::Down,
            Key::Up => NavStep::Up,
            Key::Home => NavStep::Home,
            Key::End => NavStep::End,
            _ => return Hit::Nothing,
        };
        // Past an end a menu goes round, and a field's options stay where they are.
        self.at = std::mem::take(&mut self.at).wrap(list.kind != Kind::Options);
        let to = self.at.step(step, list.items.len(), |i| list.off(i));
        self.go(to)
    }

    fn pick(&self, held: Option<usize>, list: &List) -> Hit {
        let first = || list.first().filter(|_| list.kind == Kind::Menu);
        held.or_else(first).map_or(Hit::Nothing, Hit::Pick)
    }

    fn go(&mut self, to: Option<usize>) -> Hit {
        let Some(i) = to else { return Hit::Nothing };
        self.at.set_active(Some(i));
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
            let back = KeyEvent { key: Key::Tab, mods: Mods { shift: true, ..Mods::default() } };
            for (key, dir) in [(ev(Key::Down), 1), (ev(Key::Up), -1), (ev(Key::Tab), 1), (back, -1)] {
                let expect = old_menu(off, held, dir).map_or(Hit::Nothing, Hit::Moved);
                for list in [List::menu(items(off)), List::pull_down(items(off))] {
                    assert_eq!(at(held).press(&key, 0.0, &list), expect, "{key:?} from {held:?} in {off:?}");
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
    fn a_mouse_over_what_is_no_line_lights_none_but_a_still_one_takes_nothing() {
        let mut keys = ListKeys::on(2);
        assert!(keys.leave([5.0, 5.0]));
        assert_eq!(keys.held(), None);
        assert!(!keys.leave([6.0, 5.0]), "no news: none was lit");
        // The arrows moved on under a mouse that stays where it is.
        assert!(keys.hold(1));
        assert!(!keys.leave([6.0, 5.0]));
        assert_eq!(keys.held(), Some(1));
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
        // An arrow ends the word: the next letter starts another.
        let mut keys = ListKeys::default();
        assert_eq!((typed(&mut keys, "l", 0.0), keys.press(&ev(Key::Down), 0.1, &list()), typed(&mut keys, "m", 0.2)), (Hit::Moved(0), Hit::Moved(1), Hit::Moved(2)));
        // In words that find nothing a space does nothing: "new tab" does not pick what is lit.
        assert_eq!((typed(&mut keys, "new", 26.0), typed(&mut keys, " ", 26.1), typed(&mut keys, "tab", 26.2)), (Hit::Nothing, Hit::Nothing, Hit::Nothing));
        assert_eq!(typed(&mut keys, " ", 28.0), Hit::Pick(2), "after a pause it is Return again");
        // A space that goes on with no word picks, as it always did.
        assert_eq!((typed(&mut keys, "m", 30.0), typed(&mut keys, " ", 30.1)), (Hit::Moved(2), Hit::Pick(2)));
    }

    /// The keys with a name never asked about ⌘, ⌥ and ⌃ in the menus this is made from.
    #[test]
    fn a_chord_types_no_letter_and_changes_nothing_else() {
        let list = || List::menu([Item { words: "a", submenu: true, ..Item::default() }, Item { words: "b", ..Item::default() }]);
        for mods in [Mods { cmd: true, ..Mods::default() }, Mods { alt: true, ..Mods::default() }, Mods { ctrl: true, ..Mods::default() }, Mods { shift: true, ..Mods::default() }] {
            for key in [Key::Down, Key::Up, Key::Home, Key::End, Key::Enter, Key::Escape, Key::Left, Key::Right, Key::Text(" ".into())] {
                let with = ListKeys::on(0).press(&KeyEvent { key: key.clone(), mods }, 0.0, &list());
                assert_eq!(with, ListKeys::on(0).press(&ev(key.clone()), 0.0, &list()), "{key:?} with {mods:?}");
                assert_ne!(with, Hit::Nothing, "{key:?}");
            }
            let letter = ListKeys::on(0).press(&KeyEvent { key: Key::Text("b".into()), mods }, 0.0, &list());
            assert_eq!(letter, if mods.shift { Hit::Moved(1) } else { Hit::Nothing });
        }
    }

    #[test]
    fn a_list_glanced_at_has_only_the_arrows() {
        let list = List::pull_down([Item { words: "a", ..Item::default() }]).glanced(true);
        for (key, hit) in [(Key::Down, Hit::Moved(0)), (Key::Enter, Hit::Pick(0)), (Key::Escape, Hit::Close), (Key::Tab, Hit::Nothing), (Key::Home, Hit::Nothing), (Key::Text("a".into()), Hit::Nothing)] {
            assert_eq!(ListKeys::on(0).press(&ev(key), 0.0, &list), hit);
        }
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
