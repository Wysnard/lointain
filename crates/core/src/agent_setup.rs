//! Setting up the person's own agent in the welcome: what is known of it, and the wait for them to
//! finish in Terminal. Pure; the app asks the agent (`app/src/agent_proc.rs`) and draws the step
//! (`app/src/welcome`).
//!
//! Only the agent's own last answer makes it ready, never a press; looks never pile up, and every
//! wait ends.

/// Between two looks while the person is in Terminal, in seconds.
pub const EVERY: f64 = 3.0;
/// How long the step looks by itself after a press: an install and a sign-in in the browser.
pub const WAIT: f64 = 600.0;

/// What a look at the agent found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    NotInstalled,
    SignedOut,
    /// It is here and did not say whether it is signed in: a task is tried all the same.
    Unsure,
    Ready,
}

impl Found {
    /// What a look found, from whether the program is there and what it says of its sign-in.
    pub fn of(installed: bool, signed_in: Option<bool>) -> Found {
        match (installed, signed_in) {
            (false, _) => Found::NotInstalled,
            (true, Some(true)) => Found::Ready,
            (true, Some(false)) => Found::SignedOut,
            (true, None) => Found::Unsure,
        }
    }
}

/// What the person has left to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Install,
    SignIn,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Wait {
    next: f64,
    until: f64,
}

/// What a frame asks of the app.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tick {
    /// Start a look now.
    pub look: bool,
    /// The wait is over: what is on screen changed.
    pub changed: bool,
    /// Come back in this many seconds.
    pub wake: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setup {
    found: Option<Found>,
    looking: bool,
    wait: Option<Wait>,
}

impl Setup {
    /// A state to draw, for scenes.
    pub fn seeded(found: Option<Found>, waiting: bool) -> Setup {
        Setup { found, looking: false, wait: waiting.then_some(Wait { next: f64::INFINITY, until: f64::INFINITY }) }
    }

    /// The last answer; `None` before the first.
    pub fn found(&self) -> Option<Found> {
        self.found
    }

    pub fn ready(&self) -> bool {
        self.found == Some(Found::Ready)
    }

    pub fn looking(&self) -> bool {
        self.looking
    }

    /// Whether the person was sent to Terminal and the step still looks by itself.
    pub fn waiting(&self) -> bool {
        self.wait.is_some()
    }

    pub fn need(&self) -> Option<Need> {
        match self.found? {
            Found::NotInstalled => Some(Need::Install),
            Found::SignedOut | Found::Unsure => Some(Need::SignIn),
            Found::Ready => None,
        }
    }

    /// Asks for a look. False while one is under way: that one's answer will do.
    pub fn look(&mut self) -> bool {
        !std::mem::replace(&mut self.looking, true)
    }

    /// The person was sent to Terminal at `now`.
    pub fn sent(&mut self, now: f64) {
        if !self.ready() {
            self.wait = Some(Wait { next: now + EVERY, until: now + WAIT });
        }
    }

    /// A look ended. Returns whether anything on screen changed.
    pub fn answered(&mut self, found: Found) -> bool {
        let before = self.clone();
        self.looking = false;
        self.found = Some(found);
        if found == Found::Ready {
            self.wait = None;
        }
        before.found != self.found || before.wait != self.wait || (before.looking && !self.waiting())
    }

    /// A frame at `now`. Without a wait it asks for nothing.
    pub fn tick(&mut self, now: f64) -> Tick {
        let Some(wait) = self.wait.as_mut() else { return Tick::default() };
        if now >= wait.until {
            self.wait = None;
            return Tick { changed: true, ..Tick::default() };
        }
        let look = now >= wait.next && !self.looking;
        if now >= wait.next {
            wait.next = now + EVERY;
        }
        self.looking |= look;
        Tick { look, changed: false, wake: Some(wait.next.min(wait.until) - now).filter(|w| w.is_finite()) }
    }

    /// The welcome closed: nothing looks any more.
    pub fn leave(&mut self) {
        self.wait = None;
        self.looking = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Found; 4] = [Found::NotInstalled, Found::SignedOut, Found::Unsure, Found::Ready];

    #[test]
    fn only_the_agent_s_own_yes_is_ready() {
        assert_eq!(Found::of(true, Some(true)), Found::Ready);
        assert_eq!(Found::of(true, Some(false)), Found::SignedOut);
        assert_eq!(Found::of(true, None), Found::Unsure);
        for said in [None, Some(false), Some(true)] {
            assert_eq!(Found::of(false, said), Found::NotInstalled);
        }
        let need = |f| Setup::seeded(Some(f), false).need();
        assert_eq!(ALL.map(need), [Some(Need::Install), Some(Need::SignIn), Some(Need::SignIn), None]);
        assert_eq!(Setup::default().need(), None, "nothing is asked before the first answer");
    }

    /// Every sequence of eight steps from a fresh start: the four answers, a look asked for, a
    /// press, a frame a second later, one past the next look, one past the deadline, and closing.
    #[test]
    fn every_sequence_keeps_the_rules() {
        fn walk(s: &Setup, now: f64, last: Option<Found>, depth: usize, seen: &mut usize) {
            *seen += 1;
            assert_eq!(s.found(), last, "what is shown is the last answer");
            assert_eq!(s.ready(), last == Some(Found::Ready));
            assert!(!(s.ready() && s.waiting()), "ready waits for nothing");
            // It always ends: at the latest at its deadline.
            let mut end = s.clone();
            end.tick(now + WAIT);
            assert!(!end.waiting());
            assert_eq!(end.tick(now + WAIT + 1.0), Tick::default(), "and then nothing is asked for");
            if depth == 0 {
                return;
            }
            for f in ALL.into_iter().filter(|_| s.looking()) {
                let mut n = s.clone();
                let changed = n.answered(f);
                assert!(!n.looking());
                assert_eq!(n.waiting(), s.waiting() && f != Found::Ready, "only ready ends the wait");
                assert!(changed || n.found() == s.found(), "a new answer is drawn");
                walk(&n, now, Some(f), depth - 1, seen);
            }
            let mut n = s.clone();
            assert_eq!(n.look(), !s.looking(), "looks never pile up");
            assert!(n.looking());
            walk(&n, now, last, depth - 1, seen);
            let mut n = s.clone();
            n.sent(now);
            assert_eq!(n.waiting(), !s.ready());
            walk(&n, now, last, depth - 1, seen);
            for step in [1.0, EVERY, WAIT] {
                let mut n = s.clone();
                let t = n.tick(now + step);
                assert!(!(t.look && s.looking()));
                assert_eq!(n.looking(), s.looking() || t.look);
                assert_eq!(t.wake.is_some(), n.waiting(), "a wait always comes back, nothing else does");
                assert!(t.wake.is_none_or(|w| w > 0.0 && w <= EVERY));
                assert_eq!(t.changed, s.waiting() && !n.waiting());
                assert!(t.look || step < EVERY || !n.waiting() || s.looking(), "it looks at least that often");
                walk(&n, now + step, last, depth - 1, seen);
            }
            let mut n = s.clone();
            n.leave();
            assert!(!n.waiting() && !n.looking());
            walk(&n, now, last, depth - 1, seen);
        }
        let mut seen = 0;
        walk(&Setup::default(), 100.0, None, 6, &mut seen);
        assert!(seen > 50_000, "{seen}");
    }

    #[test]
    fn a_wait_looks_every_three_seconds_until_the_answer_or_the_deadline() {
        let mut s = Setup::default();
        s.look();
        s.answered(Found::SignedOut);
        s.sent(10.0);
        let mut looks = 0;
        let mut now = 10.0;
        while s.waiting() {
            now += 0.5;
            if s.tick(now).look {
                looks += 1;
                s.answered(Found::SignedOut);
            }
        }
        assert_eq!(now, 10.0 + WAIT);
        assert_eq!(looks, 199, "one every three seconds, none at the deadline");
        assert_eq!(s.found(), Some(Found::SignedOut));
    }
}
