//! The keys held down while the command bar is open: holding ⌘, ⇧⌘ or ⌥ changes the bar's hints
//! to what Return would do with them, until they are let go.
//!
//! ⌥ hands the words to the person's agent whatever row is selected, so the selection leaves the
//! list and the agent's line takes it ([`to_agent`]). With ⌘ or ⇧⌘, Return still answers the
//! selected row: its cue says how ([`verb`], [`followup_verb`]), and ⌘ lights the rows' numbers.
//!
//! Only the look changes: the selection itself, and what each key does (`bar.rs`), stay as they
//! are. Heard by the bar's field, so a ⌘ still down from the ⌘T that opened it shows nothing.

use lointain_core::commands::Target;
use lointain_core::scope::{self, FollowupTarget, PickSearchOutcome};
use rune::{Mods, PhysicalInput, Tx};

use crate::state::{BarMode, State};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Held {
    #[default]
    Nothing,
    Command,
    ShiftCommand,
    Option,
}

impl Held {
    /// What `m` amounts to in the bar: any other mix has no hints of its own.
    pub fn of(m: Mods) -> Held {
        match (m.cmd, m.alt, m.shift, m.ctrl) {
            (true, false, false, false) => Held::Command,
            (true, false, true, false) => Held::ShiftCommand,
            (false, true, false, false) => Held::Option,
            _ => Held::Nothing,
        }
    }

    /// Return with these keys, where it answers the selected row differently from ↵ alone.
    pub fn return_keys(self) -> Option<&'static str> {
        match self {
            Held::Command => Some("⌘↵"),
            Held::ShiftCommand => Some("⇧⌘↵"),
            Held::Nothing | Held::Option => None,
        }
    }
}

fn set(s: &mut State, held: Held, tx: &mut Tx) -> bool {
    let changed = s.bar.held != held;
    if changed {
        s.bar.held = held;
        tx.instant();
    }
    changed
}

/// The field hears a modifier go down or up. True (a redraw) only when the hints change.
pub fn on_input(s: &mut State, ev: &PhysicalInput, tx: &mut Tx) -> bool {
    match ev {
        PhysicalInput::Modifiers(m) => set(s, Held::of(*m), tx),
        _ => false,
    }
}

/// The field lost the keys: whatever was held is let go somewhere else.
pub fn on_focus_lost(s: &mut State, tx: &mut Tx) {
    set(s, Held::Nothing, tx);
}

/// ⌥ is held and Return would hand the words to the person's agent.
pub fn to_agent(s: &State) -> bool {
    s.bar.held == Held::Option && crate::agent_task::words_in_bar(s).is_some()
}

/// ⌥ is held over an empty bar, where Return does nothing until a task is typed: the bar asks for
/// one, and no row looks as if Return ran it.
pub fn wants_task(s: &State) -> bool {
    s.bar.held == Held::Option
        && s.bar.scope.is_none()
        && matches!(s.bar.mode, BarMode::NewTab | BarMode::Edit)
        && s.bar.query.text.trim().is_empty()
        && crate::agent_task::offered(s)
}

fn splitting(s: &State) -> bool {
    matches!(s.bar.mode, BarMode::SplitWith | BarMode::NewSplit)
}

/// What ⇧⌘↵ says of a page: inside private browsing it is one more tab there.
fn private(s: &State) -> &'static str {
    if s.b.in_private() { "New tab" } else { "Private" }
}

/// What Return with `held` does with a row, when that is not what ↵ alone does
/// (`State::choose` and `State::choose_private`).
pub fn verb(s: &State, held: Held, target: &Target) -> Option<&'static str> {
    match (held, target) {
        (Held::Command, Target::Open(_) | Target::Search(_)) if !splitting(s) => Some("New tab"),
        (Held::ShiftCommand, Target::Open(_) | Target::Search(_) | Target::Tab(_)) => Some(private(s)),
        _ => None,
    }
}

/// The same for a follow-up row (`State::choose_followup`).
pub fn followup_verb(s: &State, held: Held, target: &FollowupTarget) -> Option<&'static str> {
    match (held, target) {
        (_, FollowupTarget::PickSearch(t)) => match scope::pick_search_step(*t, &s.bar.saved_query, &s.config().search.name, &s.config().search.url) {
            PickSearchOutcome::Execute(run) => followup_verb(s, held, &run),
            PickSearchOutcome::EnterQuery(_) => None,
        },
        (Held::Command, FollowupTarget::Search(_)) if !splitting(s) => Some("New tab"),
        (Held::ShiftCommand, FollowupTarget::Search(_) | FollowupTarget::SearchSplit(_)) => Some(private(s)),
        _ => None,
    }
}
