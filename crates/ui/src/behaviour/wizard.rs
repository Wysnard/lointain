//! What a press or a key asks of a wizard.

use rune::{Key, KeyEvent};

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
