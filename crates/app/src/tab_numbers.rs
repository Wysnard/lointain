//! ⌘ held over the sidebar: each tab that ⌘1 to ⌘9 goes to shows its number until ⌘ is let go.
//!
//! The page usually has the keys, so the engine tells of ⌘ wherever it is pressed
//! (`Event::CommandHeld`). The numbers show at once while ⌘ is held alone, and stay as digits go
//! to tabs, renumbered. The open bar's own hints are in `bar_modifiers.rs`: there ⌘1 to ⌘9 run its
//! rows, and the sidebar shows none.
//!
//! A number is drawn where [`State::numbered_tab`] says its key goes, which is what runs it too.

use std::cell::RefCell;

use lointain_core::TabId;
use rune::Tx;

use crate::state::{BarMode, State};

#[derive(Debug, Default)]
pub struct TabNumbers {
    shown: bool,
    /// The tab each number goes to and its key, as the sidebar is being drawn.
    drawn: RefCell<Vec<(TabId, String)>>,
}

impl TabNumbers {
    /// ⌘ is held.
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
    let show = held && !bar_has_digits(s);
    let changed = std::mem::replace(&mut s.tab_numbers.shown, show) != show;
    if changed {
        tx.instant();
    }
    changed
}

/// The open bar runs its own rows with ⌘1 to ⌘9 (not Find, which has none), and so does the
/// agent's card while it has the keys.
fn bar_has_digits(s: &State) -> bool {
    (s.bar.open && s.bar.mode != BarMode::Find) || crate::agent_pill::has_keys(s)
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
