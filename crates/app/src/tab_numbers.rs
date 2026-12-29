//! ⌘ held over the sidebar: each tab that ⌘1 to ⌘9 goes to shows its number until ⌘ is let go.
//!
//! The page usually has the keys, so the engine tells of ⌘ wherever it is pressed
//! (`Event::CommandHeld`). The numbers wait [`HOLD_SECS`], and any other key pressed first calls
//! them off (`Event::CommandUsed`): ⌘C and ⌘V draw nothing. Once they show, ⌘ and a digit goes to a
//! tab and they stay, renumbered. The open bar's own hints, which wait for nothing, are in
//! `bar_modifiers.rs`: there ⌘1 to ⌘9 run its rows, and the sidebar shows none.
//!
//! A number is drawn where [`State::numbered_tab`] says its key goes, which is what runs it too.

use std::cell::RefCell;
use std::time::Duration;

use lointain_core::TabId;
use rune::Tx;

use crate::state::{BarMode, State};

/// How long ⌘ is held, alone, before the numbers show.
pub const HOLD_SECS: f64 = 0.35;

#[derive(Debug, Default)]
pub struct TabNumbers {
    /// When they show (app clock), while ⌘ is held and they do not yet.
    due: Option<f64>,
    shown: bool,
    /// The tab each number goes to and its key, as the sidebar is being drawn.
    drawn: RefCell<Vec<(TabId, String)>>,
}

impl TabNumbers {
    /// ⌘ has been held long enough.
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// As when ⌘ is held (scenes).
    pub fn show_now(&mut self) {
        self.shown = true;
    }
}

/// ⌘ alone went down (`held`), or it was let go or another modifier joined it. True to redraw.
pub fn on_held(s: &mut State, held: bool, tx: &mut Tx) -> bool {
    if held {
        s.tab_numbers.due = Some(tx.clock() + HOLD_SECS);
        tx.wake_after(Duration::from_secs_f64(HOLD_SECS));
        return false;
    }
    s.tab_numbers.due = None;
    let was = std::mem::take(&mut s.tab_numbers.shown);
    if was {
        tx.instant();
    }
    was
}

/// A key was pressed with ⌘: a shortcut, so numbers not shown yet will not be.
pub fn on_used(s: &mut State) {
    s.tab_numbers.due = None;
}

/// The open bar runs its own rows with ⌘1 to ⌘9 (not Find, which has none), and so does the
/// agent's card while it has the keys.
fn bar_has_digits(s: &State) -> bool {
    (s.bar.open && s.bar.mode != BarMode::Find) || crate::agent_pill::has_keys(s)
}

pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let Some(due) = s.tab_numbers.due else { return false };
    if clock < due {
        tx.wake_after(Duration::from_secs_f64(due - clock));
        return false;
    }
    s.tab_numbers.due = None;
    if bar_has_digits(s) {
        return false;
    }
    s.tab_numbers.shown = true;
    tx.instant();
    true
}

/// Works out the numbers for the sidebar about to be drawn: none where a digit goes to no tab, and
/// none for a digit keys.toml moved off ⌘, which holding ⌘ is no part of.
pub fn draw(s: &State) {
    let mut drawn = s.tab_numbers.drawn.borrow_mut();
    drawn.clear();
    if !s.tab_numbers.shown || bar_has_digits(s) || s.confirm.is_some() {
        return;
    }
    let slots = s.numbered_slots();
    for n in 1..=9 {
        let Some(id) = s.numbered_tab(&slots, n) else { continue };
        let key = s.keymap().chords(&format!("tab.{n}")).into_iter().find(|c| c.cmd && !c.alt && !c.ctrl && !c.shift);
        // The last tab of a short list has a number of its own beside ⌘9.
        if let Some(key) = key
            && !drawn.iter().any(|(t, _)| *t == id)
        {
            drawn.push((id, key.glyphs()));
        }
    }
}

/// The key `id` wears in the sidebar being drawn.
pub fn of(s: &State, id: TabId) -> Option<String> {
    s.tab_numbers.drawn.borrow().iter().find(|(t, _)| *t == id).map(|(_, k)| k.clone())
}
