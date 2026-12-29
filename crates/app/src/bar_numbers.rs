//! ⌘1 to ⌘9 in the open command bar: which visible row each runs, and when a press must run none.
//!
//! These are the bar's own keys, as ↵ and ⌘⌫ are: `tab.1` to `tab.9` in keys.toml keep going to
//! tabs while the bar is closed, wherever they are bound, and freeing or moving them changes
//! nothing here. A ⌘ digit that keys.toml gives to something the open bar itself answers (closing
//! it, the address, Find, the sidebar) stays that command's, and its row wears no number.
//!
//! The view numbers the rows it draws ([`draw`]) and notes them, so a press runs exactly the row
//! that wore the number. Rows that move by themselves (search suggestions landing, a tab closing)
//! are not run for a moment ([`SETTLE_SECS`]): the press was aimed at what stood there before.

use std::cell::RefCell;

use lointain_core::commands::{Action, Item, Kind, Target};
use lointain_core::keys::{Chord, Key as K};
use lointain_core::scope::{BarScope, CommandScope, FollowupItem, FollowupTarget};
use rune::{Key, KeyEvent, Tx};

use crate::state::State;

/// How long a row that moved by itself is not run by its number.
pub const SETTLE_SECS: f64 = 0.6;

/// What one number ran when it was last drawn.
#[derive(Clone, Debug, PartialEq)]
enum Runs {
    Item(Target),
    Followup(FollowupTarget),
}

#[derive(Clone, Debug)]
struct Slot {
    row: usize,
    runs: Runs,
    /// When it last changed by itself, on the app clock; NaN until the next poll stamps it.
    moved: Option<f64>,
}

/// The numbered rows as last drawn.
#[derive(Clone, Debug, Default)]
pub struct Drawn(RefCell<Seen>);

#[derive(Clone, Debug, Default)]
struct Seen {
    /// What the person did to get this list: the words typed, the scope, how far it is scrolled.
    asked: Option<(String, Option<BarScope>, usize)>,
    slots: Vec<Option<Slot>>,
}

/// The commands the open bar answers itself: a digit bound to one of them keeps it.
const BAR_OWN: [&str; 4] = ["bar.open", "bar.edit", "find.open", "sidebar.focus"];

fn chord(n: usize) -> Chord {
    Chord { cmd: true, ..Chord::new(K::Char(char::from(b'0' + n as u8))) }
}

/// Whether the bar may use this digit now.
fn is_free(s: &State, n: usize) -> bool {
    s.keymap().lookup(&chord(n)).is_none_or(|id| !BAR_OWN.contains(&id))
}

/// Whether a row can be run by a number. Not one that destroys something: that takes ↵ on a row
/// the person can see is selected. Nor one that only says how to go on typing.
fn item_runs(it: &Item) -> bool {
    // The buttons for this tab have keys of their own.
    if it.kind == Kind::Here {
        return false;
    }
    match &it.target {
        Target::Action(Action::DeleteSpace | Action::EndPrivate | Action::SignOutSpace | Action::ForgetUnusedLogins) => false,
        Target::Mod(m) => !crate::appearance::is_hint(m) && !crate::settings::is_bar_error_row(m),
        _ => true,
    }
}

fn followup_runs(it: &FollowupItem) -> bool {
    !it.danger && !matches!(it.target, FollowupTarget::Prompt | FollowupTarget::Cancel)
}

/// Scopes where numbers would mislead: a name or a shortcut is being typed (one row says what
/// Return will do with it), or the rows answer a question.
fn scope_numbers(sc: &BarScope) -> bool {
    !matches!(
        sc,
        BarScope::SearchQuery { .. }
            | BarScope::Command(
                CommandScope::NewSpace
                    | CommandScope::RenameSpace { .. }
                    | CommandScope::NewKeptFolder
                    | CommandScope::NewRegularFolder
                    | CommandScope::NewTabInSplit
                    | CommandScope::ShortcutEdit(_)
                    | CommandScope::EndPrivate
                    | CommandScope::ResetSettings
            )
    )
}

/// Numbers the rows being drawn: the first of those `in_view` is ⌘1, the next ⌘2, and so on. Each
/// row's digit, if it has one; notes what each digit runs.
pub fn draw(s: &State, items: &[Item], followups: &[FollowupItem], in_view: std::ops::Range<usize>) -> Vec<Option<usize>> {
    let runs: Vec<Option<Runs>> = match &s.bar.scope {
        Some(sc) if !scope_numbers(sc) => vec![None; followups.len()],
        Some(_) => followups.iter().map(|it| followup_runs(it).then(|| Runs::Followup(it.target.clone()))).collect(),
        None => items.iter().map(|it| item_runs(it).then(|| Runs::Item(it.target.clone()))).collect(),
    };
    let mut out = vec![None; runs.len()];
    let mut slots: Vec<Option<Slot>> = vec![None; 10];
    // The buttons above the rows are no rows: the first row under them is ⌘1.
    let is_row = |i: usize| items.get(i).is_none_or(|it| it.kind != Kind::Here);
    let rows = runs.into_iter().enumerate().take(in_view.end).skip(in_view.start).filter(|(i, _)| is_row(*i)).take(9);
    for (n, (row, r)) in (1..).zip(rows) {
        let Some(runs) = r.filter(|_| is_free(s, n)) else { continue };
        out[row] = Some(n);
        slots[n] = Some(Slot { row, runs, moved: None });
    }
    let mut seen = s.bar.drawn.0.borrow_mut();
    let asked = (s.bar.query.text.clone(), s.bar.scope.clone(), in_view.start);
    if seen.asked.as_ref() == Some(&asked) {
        for (now, was) in slots.iter_mut().zip(&seen.slots) {
            let Some(now) = now else { continue };
            now.moved = match was {
                Some(was) if was.runs == now.runs => was.moved,
                _ => Some(f64::NAN),
            };
        }
    }
    *seen = Seen { asked: Some(asked), slots };
    out
}

/// Stamps what moved since the last frame (every frame while the bar is open).
pub fn poll(s: &State, clock: f64) {
    if !s.bar.open {
        return;
    }
    for slot in s.bar.drawn.0.borrow_mut().slots.iter_mut().flatten() {
        if slot.moved.is_some_and(f64::is_nan) {
            slot.moved = Some(clock);
        }
    }
}

/// The digit of a ⌘ chord, by what the key types or, on a layout whose digits need shift (AZERTY),
/// by where it sits.
fn digit(s: &State, ev: &KeyEvent, tx: &Tx) -> Option<usize> {
    let m = ev.mods;
    if !m.cmd || m.ctrl || m.alt || m.shift {
        return None;
    }
    let Key::Command(c) = &ev.key else { return None };
    if let Some(n) = c.to_digit(10) {
        return (n > 0).then_some(n as usize);
    }
    // What this layout types there may be a shortcut of its own (⌘-).
    if crate::chord_of(ev).is_some_and(|c| s.keymap().lookup(&c).is_some()) {
        return None;
    }
    physical_digit(tx)
}

/// The digit, 1 to 9, of the key pressed, by where it sits.
pub(crate) fn physical_digit(tx: &Tx) -> Option<usize> {
    use rune::PhysicalKeyCode as P;
    [P::Digit1, P::Digit2, P::Digit3, P::Digit4, P::Digit5, P::Digit6, P::Digit7, P::Digit8, P::Digit9].iter().position(|p| tx.physical_key() == Some(*p)).map(|i| i + 1)
}

/// ⌘1 to ⌘9 while the bar is open: runs the row that wears the number, exactly as ↵ on it would.
/// False for any other key, and for a digit that is another command's here.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(n) = digit(s, ev, tx) else { return false };
    if !is_free(s, n) {
        return false;
    }
    // Held down, the next list would run too. Typing with an input method, nothing.
    if tx.key_repeat() || s.bar.query.preedit().is_some() {
        return true;
    }
    let slot = s.bar.drawn.0.borrow().slots.get(n).cloned().flatten();
    let Some(slot) = slot else { return true };
    if slot.moved.is_some_and(|at| !(tx.clock() - at >= SETTLE_SECS)) {
        return true;
    }
    // The list as it is now: a row that went since it was drawn runs nothing.
    match slot.runs {
        Runs::Item(t) => {
            if let Some(it) = s.results().into_iter().nth(slot.row).filter(|it| it.target == t) {
                s.bar.sel = slot.row;
                s.choose(Some(it), false, tx);
            }
        }
        Runs::Followup(t) => {
            if let Some(it) = s.scope_items().into_iter().nth(slot.row).filter(|it| it.target == t) {
                s.bar.sel = slot.row;
                s.choose_followup(Some(it), false, false, tx);
            }
        }
    }
    true
}
