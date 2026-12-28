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

/// What a key means on step `at` of `total`, for the caller's `on_key`. ⌘ or ⌥ with Left and Right
/// goes back and on, and `Stay`s at the ends. Return is Continue: a step that has something to do
/// first takes Return before it asks here. `None` is a key that is not the wizard's.
pub fn move_for_key(ev: &KeyEvent, at: usize, total: usize) -> Option<Move> {
    let m = ev.mods;
    match ev.key {
        Key::Left if (m.cmd || m.alt) && !m.ctrl && !m.shift => Some(if at > 0 { Move::To(at - 1) } else { Move::Stay }),
        Key::Right if (m.cmd || m.alt) && !m.ctrl && !m.shift => Some(if at + 1 < total { Move::To(at + 1) } else { Move::Stay }),
        Key::Enter if !m.cmd && !m.alt && !m.ctrl => Some(onward(at, total)),
        _ => None,
    }
}

/// Whether the control that has the focus keeps this key, so the wizard leaves it alone. One reached
/// with the keys, which shows its ring, keeps Return. One only clicked shows none, and Return goes on. A
/// text field keeps every key: give it an `on_enter` that goes on. `home` is the key of the element that
/// hears the wizard's keys, with `on_key_preview`: `on_key` would come after a control that takes Return.
pub fn is_taken(ev: &KeyEvent, home: &str, tx: &Tx) -> bool {
    tx.text_focused() || ev.key == Key::Enter && tx.focus_visible() && tx.focused().is_some_and(|key| key != home)
}

/// Keeps the keys in the wizard named `key` after a move. One of its buttons that has the ring keeps
/// it, so Back can be pressed again. Anything else gives the focus to `home`: what the step held is
/// gone, as Back is on the first step.
pub fn keep_focus(what: Move, key: &str, home: &str, tx: &mut Tx) {
    let own = tx.focused().and_then(|k| k.strip_prefix(key)).and_then(|k| k.strip_prefix('-'));
    let stays = match (what, own) {
        (Move::Stay, _) => return,
        (Move::To(step), Some("back")) => step > 0,
        (Move::To(_), Some(own)) => ["next", "skip"].contains(&own),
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
