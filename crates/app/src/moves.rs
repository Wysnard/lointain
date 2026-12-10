//! "Move tab to Work" in the command bar: the keyboard's way to do what dropping a tab on a
//! space's dot does (`drag.rs`). One command per other space, while a tab is selected.
//!
//! Cut: delete this file and its `mod moves;` line in lib.rs, and in state.rs the
//! `moves::commands` line in `results` and the `moves::run` call in `choose`.

use lointain_core::SpaceId;
use lointain_core::commands::ModCommand;

use crate::drag::Spot;
use crate::state::State;

const PREFIX: &str = "move-tab:";

/// One command per space the selected tab could go to.
pub fn commands(s: &State) -> Vec<ModCommand> {
    if s.b.current().active.is_none() {
        return vec![];
    }
    s.b.spaces
        .iter()
        // Never across the private line: the model refuses that move (its page lives in one
        // cookie jar or the other), so the bar does not offer it.
        .filter(|sp| sp.id != s.b.active_space && sp.private == s.b.in_private())
        .map(|sp| ModCommand { id: format!("{PREFIX}{}", sp.id.0), title: format!("Move tab to {}", sp.name), keywords: "move send tab space workspace".into() })
        .collect()
}

/// Runs `id` when it is a move command. False for anything else.
pub fn run(s: &mut State, id: &str) -> bool {
    let Some(space) = id.strip_prefix(PREFIX).and_then(|n| n.parse().ok()).map(SpaceId) else { return false };
    if let Some(t) = s.b.current().active {
        s.drop_tab(t, Spot::Space(space));
    }
    true
}
