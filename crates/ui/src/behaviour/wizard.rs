//! What a press or a key asks of a wizard.

use rune::{Key, KeyEvent, Tx};

/// What the person asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// To this step, from the steps at the top, Back, Continue or the keys. A press on the name of
    /// the step on screen gives that same step.
    To(usize),
    /// Nowhere: a key that would go past either end. It is the wizard's all the same, so the caller
    /// takes it.
    Stay,
    /// Continue, on the last step.
    Finish,
    /// Leave without the rest.
    Skip,
}

/// Where Continue leads from step `at` of `total`.
pub(crate) fn onward(at: usize, total: usize) -> Move {
    if at + 1 < total { Move::To(at + 1) } else { Move::Finish }
}

/// What a key means on step `at` of `total`, for the caller's `on_key_preview`, once
/// [`is_taken`] said no. ⌘ or ⌥ with Left and Right goes back and on, and `Stay`s at the ends. Return
/// is Continue: a step that has something to do first takes Return before it asks here. `None` is a
/// key that is not the wizard's.
pub fn move_for_key(ev: &KeyEvent, at: usize, total: usize) -> Option<Move> {
    let m = ev.mods;
    match ev.key {
        Key::Left if (m.cmd || m.alt) && !m.ctrl && !m.shift => Some(if at > 0 { Move::To(at - 1) } else { Move::Stay }),
        Key::Right if (m.cmd || m.alt) && !m.ctrl && !m.shift => Some(if at + 1 < total { Move::To(at + 1) } else { Move::Stay }),
        Key::Enter if !m.cmd && !m.alt && !m.ctrl => Some(onward(at, total)),
        _ => None,
    }
}

/// Whether what has the focus keeps this key, so the wizard named `key` leaves it alone. Return is a
/// button's own when it was reached with the keys and shows its ring: Back, Continue and Skip, and the
/// step's own `buttons`, by their keys. With the ring on anything else, or after a click, Return goes on.
/// A text field keeps every key: give it an `on_enter` that goes on. Hear the wizard's keys with
/// `on_key_preview`: `on_key` would come after a control that takes Return for itself.
pub fn is_taken(ev: &KeyEvent, key: &str, buttons: &[&str], tx: &Tx) -> bool {
    let on_a_button = || tx.focused().is_some_and(|on| buttons.contains(&on) || own(on, key).is_some_and(|part| BUTTONS.contains(&part)));
    tx.text_focused() || ev.key == Key::Enter && tx.focus_visible() && on_a_button()
}

/// The parts of a wizard that are buttons.
const BUTTONS: [&str; 3] = ["back", "next", "skip"];

/// Which part of the wizard named `key` the element `on` is: `back` for `key-back`.
fn own<'a>(on: &'a str, key: &str) -> Option<&'a str> {
    on.strip_prefix(key)?.strip_prefix('-')
}

/// Keeps the keys in the wizard named `key` after a move. One of its buttons that has the ring keeps
/// it, so Back can be pressed again, and so does the name of the step gone to. Anything else gives the
/// focus to `home`, the element that hears the wizard's keys: what the step held is gone, as Back is on
/// the first step.
pub fn keep_focus(what: Move, key: &str, home: &str, tx: &mut Tx) {
    let stays = match (what, tx.focused().and_then(|on| own(on, key))) {
        (Move::Stay, _) => return,
        (Move::To(step), Some("back")) => step > 0,
        (Move::To(step), Some(part)) => BUTTONS.contains(&part) || part.strip_prefix("step-") == Some(step.to_string().as_str()),
        _ => false,
    };
    if !(stays && tx.focus_visible()) {
        tx.focus(home.to_string(), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    #[test]
    fn the_keys_go_back_and_on_and_stay_at_the_ends() {
        let press = |key: Key, mods: Mods, at| move_for_key(&KeyEvent { key, mods }, at, 3);
        let (none, cmd, alt) = (Mods::default(), Mods { cmd: true, ..Mods::default() }, Mods { alt: true, ..Mods::default() });
        for m in [cmd, alt] {
            assert_eq!([0, 1, 2].map(|at| press(Key::Left, m, at)), [Some(Move::Stay), Some(Move::To(0)), Some(Move::To(1))]);
            assert_eq!([0, 1, 2].map(|at| press(Key::Right, m, at)), [Some(Move::To(1)), Some(Move::To(2)), Some(Move::Stay)]);
            assert_eq!(press(Key::Enter, m, 0), None, "a chord is not Continue");
        }
        assert_eq!([0, 1, 2].map(|at| press(Key::Enter, none, at)), [Some(Move::To(1)), Some(Move::To(2)), Some(Move::Finish)]);
        assert_eq!((press(Key::Left, none, 1), press(Key::Down, none, 1)), (None, None), "the step's own");
        assert_eq!(press(Key::Left, Mods { shift: true, ..cmd }, 1), None);
    }
}
