//! The pill a task from the bar shows as: which shape it has, from what the run does and what the
//! person did with it. Pure; the app (`app/src/agent_pill.rs`) draws it and keeps one a Space.
//! Where it is over the page is `agent_place.rs`.
//!
//! Three rules hold whatever happens. Progress never changes the shape. A run at work and an open
//! question are always in sight: as the card, or as one line once the person made it small. An
//! ending always shows, until the person closes it.

/// What the run is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    Works,
    /// Question number so-and-so is open.
    Asks(u64),
    /// It is over, with an answer.
    Answered,
    /// It is over without one. A task the person stopped is not this: they know.
    Failed,
}

impl Phase {
    pub fn over(self) -> bool {
        matches!(self, Phase::Answered | Phase::Failed)
    }

    /// Something here waits for the person.
    pub fn waits(self) -> bool {
        self != Phase::Works
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Hidden,
    /// One line over the page.
    Pill,
    /// What it does, asks, found, or why it could not run, with a field to type in.
    Card,
}

/// What the person did with a pill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pill {
    /// They opened the card, and it stays until they make it small.
    open: bool,
    /// The question they made small.
    put_off: Option<u64>,
    /// They made the ending small.
    shrunk: bool,
    closed: bool,
}

impl Pill {
    /// For a run that takes the place of one the person has the card of.
    pub fn opened() -> Pill {
        Pill { open: true, ..Pill::default() }
    }

    pub fn shape(self, phase: Phase) -> Shape {
        match phase {
            Phase::Works if self.open => Shape::Card,
            Phase::Works => Shape::Pill,
            Phase::Asks(id) if self.put_off == Some(id) => Shape::Pill,
            Phase::Asks(_) => Shape::Card,
            Phase::Answered | Phase::Failed if self.closed => Shape::Hidden,
            Phase::Answered | Phase::Failed if self.shrunk => Shape::Pill,
            Phase::Answered | Phase::Failed => Shape::Card,
        }
    }

    /// The person opened the card themselves, and has not made it small since.
    pub fn is_open(self) -> bool {
        self.open
    }

    /// The person opens the card. One opened for a question goes back to how it was before it.
    pub fn open(&mut self, phase: Phase) {
        match phase {
            Phase::Works => self.open = true,
            Phase::Asks(_) => self.put_off = None,
            Phase::Answered | Phase::Failed => (self.open, self.shrunk) = (true, false),
        }
    }

    /// Back to one line.
    pub fn shrink(&mut self, phase: Phase) {
        self.open = false;
        match phase {
            Phase::Works => {}
            Phase::Asks(id) => self.put_off = Some(id),
            Phase::Answered | Phase::Failed => self.shrunk = true,
        }
    }

    /// Done with an ending. Work and a question cannot be closed.
    pub fn close(&mut self, phase: Phase) {
        if phase.over() {
            (self.open, self.closed) = (false, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const PHASES: [Phase; 5] = [Phase::Works, Phase::Asks(1), Phase::Asks(2), Phase::Answered, Phase::Failed];

    /// Every state a pill can reach, over two questions and every phase, with what must hold in
    /// each: the whole machine is small enough to walk.
    #[test]
    fn a_question_and_an_ending_are_never_out_of_sight_unasked() {
        let (mut seen, mut todo) = (HashSet::new(), vec![Pill::default()]);
        while let Some(p) = todo.pop() {
            if !seen.insert(p) {
                continue;
            }
            for phase in PHASES {
                let shape = p.shape(phase);
                match phase {
                    Phase::Works => assert_eq!(shape, if p.open { Shape::Card } else { Shape::Pill }, "{p:?}: only the person opens it at work"),
                    Phase::Asks(id) => assert_eq!(shape, if p.put_off == Some(id) { Shape::Pill } else { Shape::Card }, "{p:?}: a question is in sight"),
                    Phase::Answered | Phase::Failed if p.closed => assert_eq!(shape, Shape::Hidden, "{p:?}"),
                    Phase::Answered | Phase::Failed => assert_eq!(shape, if p.shrunk { Shape::Pill } else { Shape::Card }, "{p:?}"),
                }

                let mut opened = p;
                opened.open(phase);
                assert!(shape == Shape::Hidden || opened.shape(phase) == Shape::Card, "{p:?} {phase:?}: opened, it is the card");

                let mut small = p;
                small.shrink(phase);
                assert!(shape == Shape::Hidden || small.shape(phase) == Shape::Pill, "{p:?} {phase:?}: made small, it is one line");
                // Making one thing small makes nothing else that waits less than it was.
                for other in PHASES.into_iter().filter(|o| *o != phase && o.waits() && !(o.over() && phase.over()) && !matches!((o, phase), (Phase::Asks(_), Phase::Asks(_)))) {
                    assert_eq!(small.shape(other), p.shape(other), "{p:?} {phase:?} {other:?}");
                }

                let mut closed = p;
                closed.close(phase);
                if phase.over() {
                    assert_eq!(closed.shape(phase), Shape::Hidden, "{p:?} {phase:?}");
                    assert!(!closed.is_open(), "{p:?}: nothing is held open by it");
                } else {
                    assert_eq!(closed, p, "{phase:?} cannot be closed");
                }
                todo.extend([opened, small, closed]);
            }
        }
        assert_eq!(seen.len(), 24, "every mix of the four: {seen:?}");
    }

    #[test]
    fn a_question_opens_the_card_and_then_it_is_as_it_was() {
        let mut p = Pill::default();
        assert_eq!((p.shape(Phase::Works), p.shape(Phase::Asks(7))), (Shape::Pill, Shape::Card));
        p.shrink(Phase::Asks(7));
        assert_eq!((p.shape(Phase::Asks(7)), p.shape(Phase::Asks(8))), (Shape::Pill, Shape::Card), "another question is another matter");
        p.open(Phase::Asks(7));
        assert_eq!((p.shape(Phase::Asks(7)), p.shape(Phase::Works)), (Shape::Card, Shape::Pill), "answered, it is small again");
        p.open(Phase::Works);
        assert_eq!(PHASES.map(|phase| p.shape(phase)), [Shape::Card; 5], "opened, it stays open through all of it");
    }

    #[test]
    fn an_ending_made_small_opens_again_and_closed_it_is_gone() {
        for ending in [Phase::Answered, Phase::Failed] {
            let mut p = Pill::default();
            p.shrink(ending);
            assert_eq!(p.shape(ending), Shape::Pill);
            p.open(ending);
            assert_eq!(p.shape(ending), Shape::Card);
            p.close(ending);
            assert_eq!(p.shape(ending), Shape::Hidden);
        }
    }
}
