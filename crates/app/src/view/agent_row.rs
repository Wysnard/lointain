//! What an agent's folder wears: its agent's mark, with the time while its run goes and how it ended
//! after. What the agent says and what is said to it are the pill's (`agent_pill.rs`).

use crate::look::Text;
use std::time::Duration;

use lointain_core::agent_task::Outcome;
use lointain_core::{Folder, FolderId};
use rune::{El, Tx, icon, row, text};

use crate::agent_rows::{self, Running};
use crate::icons;
use crate::look::Look;
use crate::state::State;

/// The room a handed-back folder's [`mark`] takes in its row, with what is around it.
pub const MARK_W: f32 = 37.0;

/// What the header carries at its end: the time and the spark while a run goes, a check once it
/// is handed back. A task that left no answer is not checked off: it has a mark of its own.
pub fn mark(l: &Look, fid: FolderId, f: &Folder, run: Option<&Running>) -> Option<El> {
    let o = f.owner.as_ref()?;
    let base = row().key(format!("folder-agent-{}", fid.0)).gap(5.0).center_y().shrink_by(0.0);
    if o.done {
        let (glyph, ink, said) = match agent_rows::unanswered(f) {
            None => (&icons::CHECK, l.command_tone().ink, "Handed back"),
            Some(Outcome::Stopped) => (&icons::MINUS, l.muted_foreground, "Stopped"),
            Some(_) => (&icons::ALERT, l.muted_foreground, "Did not finish"),
        };
        return Some(base.label(format!("{said}: {}", o.agent)).child(icons::agent_el(l, &o.agent, 12.0)).child(icon(glyph, 11.0).color(ink).shrink_by(0.0)));
    }
    let time = run.map(|r| r.time.clone());
    let label = match &time {
        Some(t) => format!("Agent working: {}, {t}", o.agent),
        None => format!("Agent working: {}", o.agent),
    };
    let mut base = base.label(label);
    if let Some(t) = time {
        base = base.child(
            text(t)
                .key(format!("folder-clock-{}", fid.0))
                .font(l.font(Text::Note, 450.0).features("'tnum' 1"))
                .color(l.muted_foreground)
                .shrink_by(0.0)
                // The clock ticks only while someone can see it.
                .on_visible(move |s: &mut State, on: bool, tx: &mut Tx| {
                    agent_rows::clock_in_view(s, fid, on);
                    tx.live_only();
                    tx.wake_after(Duration::ZERO);
                }),
        );
    }
    Some(base.child(icons::agent_el(l, &o.agent, 12.0)))
}
