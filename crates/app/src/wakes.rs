//! The keys of the wakes that `poll` asks for again on every frame while something waits. Rune keeps
//! every plain `wake_after`, so a fixed delay asked that way adds a timer per frame, and each one
//! that fires adds another. A key moves one pending wake instead. One list, so no two share a key.

use rune::WakeKey;

/// A task handed to the agent (`agent_task.rs`).
pub(crate) const AGENT_TASK: WakeKey = WakeKey::new(1);
/// The note under a setting that was just saved (`lib.rs`).
pub(crate) const SETTINGS_NOTE: WakeKey = WakeKey::new(2);
/// A command of the CLI or an agent that waits (`ipc.rs`).
pub(crate) const COMMANDS: WakeKey = WakeKey::new(3);
/// A press that gave the agent's card the keys (`agent_pill.rs`).
pub(crate) const CARD_PRESS: WakeKey = WakeKey::new(4);
/// The welcome's answers still out (`welcome/mod.rs`).
pub(crate) const WELCOME_JOBS: WakeKey = WakeKey::new(5);
/// A dev poke waiting for its next step (`poke.rs`).
pub(crate) const POKES: WakeKey = WakeKey::new(6);
