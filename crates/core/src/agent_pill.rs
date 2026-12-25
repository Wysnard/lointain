//! The pill a task from the bar shows as: which shape it has, from what the run does and what the
//! person did with it. Pure; the app (`app/src/agent_pill.rs`) draws it and keeps one a Space.
//!
//! Three rules hold whatever happens. Progress never changes the shape. An open question is always
//! in sight: grown over the page, or as "Needs you" once put off. An ending always shows, until
//! the person closes it.

/// What the run is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// Off the page: a line at the sidebar's foot.
    Line,
    /// One line over the page's foot, while it works.
    Pill,
    /// The question, the answer, or why it could not run, with its buttons.
    Grown,
}

impl Shape {
    pub fn over_the_page(self) -> bool {
        matches!(self, Shape::Pill | Shape::Grown)
    }
}

/// What the person did with a pill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pill {
    minimized: bool,
    put_off: Option<u64>,
    collapsed: bool,
    closed: bool,
}

impl Pill {
    pub fn shape(self, phase: Phase) -> Shape {
        match phase {
            Phase::Works if self.minimized => Shape::Line,
            Phase::Works => Shape::Pill,
            Phase::Asks(id) if self.put_off == Some(id) => Shape::Line,
            Phase::Asks(_) => Shape::Grown,
            Phase::Answered if self.closed => Shape::Hidden,
            Phase::Answered if self.collapsed => Shape::Pill,
            Phase::Answered => Shape::Grown,
            Phase::Failed if self.closed => Shape::Hidden,
            Phase::Failed => Shape::Grown,
        }
    }

    /// Shrinks a finished answer back to a one-line pill over the page without closing it.
    pub fn collapse(&mut self, phase: Phase) {
        if phase == Phase::Answered {
            self.collapsed = true;
        }
    }

    /// Expands a collapsed finished answer back out.
    pub fn expand(&mut self) {
        self.collapsed = false;
    }

    /// Out of the way: a running task goes to the sidebar, its question is put off, and an ending
    /// is closed (its folder keeps it).
    pub fn put_away(&mut self, phase: Phase) {
        match phase {
            Phase::Works => self.minimized = true,
            Phase::Asks(id) => {
                self.put_off = Some(id);
                self.minimized = true;
            }
            Phase::Answered | Phase::Failed => self.closed = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Every state a pill can reach, over two questions and every phase, with what must hold in
    /// each: the whole machine is small enough to walk.
    #[test]
    fn a_question_and_an_ending_are_never_out_of_sight_unasked() {
        let phases = [Phase::Works, Phase::Asks(1), Phase::Asks(2), Phase::Answered, Phase::Failed];
        let key = |p: &Pill| (p.minimized, p.put_off, p.collapsed, p.closed);
        let (mut seen, mut todo) = (BTreeSet::new(), vec![Pill::default()]);
        while let Some(p) = todo.pop() {
            if !seen.insert(key(&p)) {
                continue;
            }
            for phase in phases {
                let shape = p.shape(phase);
                // Something the person has not put away is over the page.
                match phase {
                    Phase::Asks(id) if p.put_off != Some(id) => assert_eq!(shape, Shape::Grown, "{p:?}"),
                    Phase::Asks(_) => assert_eq!(shape, Shape::Line, "{p:?}: a question is still in sight"),
                    Phase::Works => assert_ne!(shape, Shape::Hidden, "{p:?}: a run is always in sight"),
                    Phase::Answered if !p.closed && p.collapsed => assert_eq!(shape, Shape::Pill, "{p:?}"),
                    Phase::Answered | Phase::Failed if !p.closed => assert_eq!(shape, Shape::Grown, "{p:?}"),
                    Phase::Answered | Phase::Failed => assert_eq!(shape, Shape::Hidden, "{p:?}"),
                }
                let mut next = p;
                next.put_away(phase);
                assert!(!next.shape(phase).over_the_page(), "{p:?} {phase:?}: put away leaves nothing over the page");
                // Putting one thing away hides nothing else that waits.
                for other in phases.into_iter().filter(|o| *o != phase && o.waits() && !(o.over() && phase.over())) {
                    assert_eq!(next.shape(other), p.shape(other).max_sight(next.shape(other)), "{p:?} {phase:?} {other:?}");
                }
                todo.push(next);

                let mut shrunk = p;
                shrunk.collapse(phase);
                if phase == Phase::Answered && !p.closed {
                    assert_eq!(shrunk.shape(phase), Shape::Pill, "{p:?}: collapsed answer stays in sight as a pill");
                }
                todo.push(shrunk);

                let mut expanded = p;
                expanded.expand();
                if phase == Phase::Answered && !p.closed {
                    assert_eq!(expanded.shape(phase), Shape::Grown, "{p:?}: expanded answer grows back");
                }
                todo.push(expanded);
            }
        }
        assert_eq!(seen.len(), 16, "{seen:?}");
    }

    impl Shape {
        /// `now`, unless it shows less than `self` did.
        fn max_sight(self, now: Shape) -> Shape {
            if self.over_the_page() && !now.over_the_page() { self } else { now }
        }
    }

    #[test]
    fn a_minimized_task_grows_for_its_question_and_goes_back_after() {
        let mut p = Pill::default();
        p.put_away(Phase::Works);
        assert_eq!(p.shape(Phase::Works), Shape::Line);
        assert_eq!(p.shape(Phase::Asks(7)), Shape::Grown);
        assert_eq!(p.shape(Phase::Works), Shape::Line, "answered, it is out of the way again");
        p.put_away(Phase::Asks(7));
        assert_eq!(p.shape(Phase::Asks(7)), Shape::Line);
        assert_eq!(p.shape(Phase::Asks(8)), Shape::Grown, "another question is another matter");
        assert_eq!(p.shape(Phase::Answered), Shape::Grown);
    }

    #[test]
    fn a_finished_answer_can_collapse_to_a_pill_and_expand_again() {
        let mut p = Pill::default();
        assert_eq!(p.shape(Phase::Answered), Shape::Grown);
        p.collapse(Phase::Answered);
        assert_eq!(p.shape(Phase::Answered), Shape::Pill);
        p.expand();
        assert_eq!(p.shape(Phase::Answered), Shape::Grown);
        p.collapse(Phase::Answered);
        p.put_away(Phase::Answered);
        assert_eq!(p.shape(Phase::Answered), Shape::Hidden);
    }
}
