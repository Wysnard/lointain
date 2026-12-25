use std::collections::BTreeMap;

use super::*;

const A: FolderId = FolderId(1);
const B: FolderId = FolderId(2);

#[test]
fn an_agents_words_are_one_clean_capped_line() {
    assert_eq!(agent_text("  checking\n\tdates \r\n on  nuvolau  ", 80), "checking dates on nuvolau");
    // Direction and invisible characters, controls, and Unicode's own line breaks go.
    assert_eq!(agent_text("pay\u{202e}lap\u{2066}\u{200f}\u{061c}\u{200b}\u{feff}\u{7}\u{1b}[31m", 80), "paylap[31m");
    assert_eq!(agent_text("one\u{2028}two\u{2029}three\u{85}four", 80), "one two three four");
    // Accents stay; a tower of them does not.
    assert_eq!(agent_text("é e\u{301} z\u{301}\u{302}\u{303}\u{304}\u{305}", 80), "é e\u{301} z\u{301}\u{302}");
    // Emoji joined with ZWJ and Persian's ZWNJ are left alone.
    assert_eq!(agent_text("👩\u{200d}💻 می\u{200c}شود", 80), "👩\u{200d}💻 می\u{200c}شود");
    // Markup and addresses are just characters.
    assert_eq!(agent_text("<b>x</b> [go](https://evil.example)", 80), "<b>x</b> [go](https://evil.example)");
    // Capped at the limit, the cut marked, however much was sent.
    assert_eq!(agent_text(&"a".repeat(100_000), 10), "aaaaaaaaa…");
    assert_eq!(agent_text("abcd efgh ijkl", 9), "abcd efg…");
    assert_eq!(agent_text("abcd efgh", 9), "abcd efgh");
    assert_eq!(agent_text("abcd efgh ijkl", 6), "abcd…", "no space before the mark");
    for max in 1..12 {
        for text in ["", " ", "a b c d e f g", "éééééé", "a\n\n\nb", "ab  cd  ef"] {
            let out = agent_text(text, max);
            assert!(out.chars().count() <= max, "{text:?} at {max}: {out:?}");
            assert!(!out.contains('\n') && !out.starts_with(' ') && !out.ends_with(' '), "{out:?}");
        }
    }
}

#[test]
fn what_lointain_saw_has_no_quotes_and_what_the_agent_said_has_them() {
    assert_eq!(observed("claude", Some("rifugio.it"), None, 1, None), "claude is opening rifugio.it");
    assert_eq!(observed("claude", None, Some((Verb::Read, "rifugio.it", 0)), 2, None), "claude is reading rifugio.it");
    assert_eq!(observed("claude", None, Some((Verb::Type, "", 14_999)), 2, None), "claude is typing on a page");
    assert_eq!(observed("claude", None, Some((Verb::Click, "a.it", 15_000)), 1, Some("a.it")), "claude has a.it open", "an old command is not what it is doing");
    assert_eq!(observed("claude", None, None, 0, None), "claude has no tabs yet");
    assert_eq!(observed("claude", None, None, 3, Some("a.it")), "claude has 3 tabs open");
    for (name, first, within) in [("claude", YOUR_AGENT, "your agent"), ("Claude Code", YOUR_AGENT, "your agent"), ("codex", YOUR_AGENT, "your agent"), ("research bot", "research bot", "research bot")] {
        assert_eq!((called(name), called_within(name)), (first, within), "a mark takes a known name's place, any other name stays");
    }
    assert_eq!(quoted("claude", "", "done"), "claude: “done”");
    assert_eq!(quoted("claude", " asks", "ok?"), "claude asks: “ok?”");
    assert_eq!(handed_back("claude", 0), "claude handed back no tabs");
    assert_eq!(handed_back("claude", 1), "claude handed back 1 tab");
    assert_eq!(handed_back("claude", 3), "claude handed back 3 tabs");
}

#[test]
fn the_clock_names_the_time_and_when_it_next_changes() {
    for (ms, shown) in [(0, "0 s"), (59_999, "59 s"), (60_000, "1 min"), (119_999, "1 min"), (600_000, "10 min"), (3_599_999, "59 min"), (3_900_000, "1 h 5 min")] {
        assert_eq!(elapsed(ms), shown, "{ms}");
    }
    // Every change of the shown time is where `elapsed_changes_in` said, and nowhere between.
    let mut at = 0;
    while at < 2 * 3_600_000 {
        let next = at + elapsed_changes_in(at);
        assert_eq!(elapsed(at), elapsed(next - 1), "{at}");
        assert_ne!(elapsed(at), elapsed(next), "{at}");
        at = next;
    }
}

#[test]
fn a_question_has_safe_words_and_labels() {
    let mut desk = Desk::default();
    let id = desk.ask(A, " fill in\nthe dates? ", Some("Allow on this site"), None, 0, 1000).unwrap();
    let q = desk.on(A).unwrap();
    assert_eq!((q.id, q.text.as_str(), q.yes.as_str(), q.no.as_str()), (id, "fill in the dates?", "Allow on this site", "No"));
    // Lointain's own verbs cannot be an agent's button.
    desk.quit();
    desk.ask(A, "?", Some("Keep"), Some("  let GO "), 0, 1000).unwrap();
    assert_eq!((desk.on(A).unwrap().yes.as_str(), desk.on(A).unwrap().no.as_str()), ("Yes", "No"));
    // Words that would have to be cut are refused: nobody answers what they cannot read.
    let long = "a".repeat(MAX_QUESTION + 1);
    assert_eq!(desk.ask(B, &long, None, None, 0, 1000), Err(AskRefused::TooLong));
    assert_eq!(desk.ask(B, "Go?", Some(&"b".repeat(MAX_ANSWER + 1)), None, 0, 1000), Err(AskRefused::TooLong));
    assert_eq!(desk.ask(B, " \u{200b}\n", None, None, 0, 1000), Err(AskRefused::Empty));
    // No wait is endless.
    desk.quit();
    desk.ask(A, "?", None, None, 5, u64::MAX).unwrap();
    assert_eq!(desk.on(A).unwrap().deadline_ms, 5 + MAX_WAIT_SECS * 1000);
}

#[test]
fn an_answer_needs_the_current_question_and_a_moment() {
    let mut desk = Desk::default();
    let id = desk.ask(A, "?", None, None, 0, 11_000).unwrap();
    assert_eq!(desk.answer(A, id, true, 9000), None, "never on screen, however long it waited");
    desk.see(A, true, 1000);
    desk.see(A, false, 1200);
    desk.see(A, true, 1000);
    desk.see(A, true, 2000); // still there: the wait does not start over
    assert_eq!(desk.answer(A, id, true, 1000 + ANSWER_GUARD_MS - 1), None, "too young");
    assert_eq!(desk.answer(A, id + 1, true, 5000), None, "not this question");
    assert_eq!(desk.answer(B, id, true, 5000), None, "not this run");
    assert_eq!(desk.answer(A, id, true, 11_000), None, "past its time");
    assert_eq!(desk.answer(A, id, false, 1000 + ANSWER_GUARD_MS), Some(Ending::Answered(false)));
    assert_eq!(desk.answer(A, id, true, 6000), None, "once");
}

// ---- Every order of events ------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum Step {
    Ask(FolderId),
    /// Press the button of the `n`th question ever asked.
    Press(u64, bool),
    /// The buttons of the run's question come on screen, or leave it.
    See(FolderId, bool),
    Wait,
    RunEnds(FolderId),
    CallerDies(u64),
    Quit,
}

/// The world a sequence leaves behind: who was told what.
#[derive(Clone, Default)]
struct World {
    desk: Desk,
    now: u64,
    over: Vec<FolderId>,
    dead: Vec<u64>,
    /// Each question asked: its run, when, and every ending it got.
    asked: BTreeMap<u64, (FolderId, u64, Vec<Ending>)>,
}

// Longer than the guard, so a press can land, and short enough for two waits to pass it.
const WAIT: u64 = 3000;

impl World {
    fn told(&mut self, ended: Vec<(u64, Ending)>) {
        for (id, why) in ended {
            self.asked.get_mut(&id).expect("an ending for a question that was asked").2.push(why);
        }
    }

    /// The app's frame: whatever can end by itself does.
    fn frame(&mut self) {
        let (over, dead) = (self.over.clone(), self.dead.clone());
        let ended = self.desk.sweep(self.now, |f| !over.contains(&f), |id| dead.contains(&id));
        self.told(ended);
    }

    fn step(&mut self, s: Step) {
        match s {
            Step::Ask(f) => {
                if self.over.contains(&f) {
                    return; // the token gate refuses it
                }
                let had = self.desk.on(f).cloned();
                match self.desk.ask(f, "?", None, None, self.now, WAIT) {
                    Ok(id) => {
                        assert!(had.is_none(), "a second question over an open one");
                        assert!(self.asked.insert(id, (f, self.now, vec![])).is_none(), "an id used twice");
                    }
                    Err(e) => {
                        assert_eq!(e, AskRefused::AlreadyOpen);
                        assert_eq!(self.desk.on(f).cloned(), had, "a refusal changes nothing");
                    }
                }
            }
            Step::Press(id, yes) => {
                let Some(&(f, at, _)) = self.asked.get(&id) else { return };
                let before = self.desk.on(f).cloned();
                match self.desk.answer(f, id, yes, self.now) {
                    Some(why) => {
                        assert_eq!(why, Ending::Answered(yes));
                        let seen = before.as_ref().and_then(|q| q.seen_ms).expect("an answer to buttons never on screen");
                        assert!(self.now >= seen + ANSWER_GUARD_MS && self.now < at + WAIT);
                        self.told(vec![(id, why)]);
                    }
                    None => assert_eq!(self.desk.on(f).cloned(), before, "a press that does nothing changes nothing"),
                }
            }
            Step::See(f, on) => self.desk.see(f, on, self.now),
            Step::Wait => self.now += 1600,
            Step::RunEnds(f) => self.over.push(f),
            Step::CallerDies(id) => self.dead.push(id),
            Step::Quit => {
                let ended = self.desk.quit();
                self.told(ended);
            }
        }
        self.frame();
        self.check();
    }

    /// What always holds.
    fn check(&self) {
        for (&id, (f, _, endings)) in &self.asked {
            let open = self.desk.on(*f).is_some_and(|q| q.id == id);
            assert_eq!(endings.len(), usize::from(!open), "question {id} must have one ending or be open: {endings:?}");
            if open {
                assert!(!self.over.contains(f), "an open question on a run that is over");
                assert!(!self.dead.contains(&id), "an open question nobody waits on");
            }
        }
    }
}

#[test]
fn every_question_ends_once_in_every_order_of_events() {
    let steps = [
        Step::Ask(A),
        Step::Ask(B),
        Step::Press(1, true),
        Step::Press(2, false),
        Step::See(A, true),
        Step::See(A, false),
        Step::Wait,
        Step::RunEnds(A),
        Step::CallerDies(1),
        Step::Quit,
    ];
    fn walk(w: &World, steps: &[Step], depth: usize, seen: &mut u64) {
        // Liveness: given frames and time, every open question ends.
        let mut later = w.clone();
        later.now += WAIT;
        later.frame();
        later.check();
        assert!(later.desk.is_empty(), "a question outlived its deadline");
        *seen += 1;
        if depth == 0 {
            return;
        }
        for &s in steps {
            let mut next = w.clone();
            next.step(s);
            walk(&next, steps, depth - 1, seen);
        }
    }
    let mut seen = 0;
    walk(&World::default(), &steps, 6, &mut seen);
    assert_eq!(seen, (0..=6).map(|d| (steps.len() as u64).pow(d)).sum::<u64>());
}

#[test]
fn a_held_press_is_lointain_s_question_and_words_answer_any() {
    let mut d = Desk::default();
    let (f, g) = (FolderId(1), FolderId(2));
    let id = d.hold(f, "Press “Pay” on a.example?", "Yes, press it", "Not now", 0).unwrap();
    assert!(d.on(f).unwrap().ours);
    assert_eq!(d.hold(f, "Another?", "Yes", "No", 0), None, "one at a time");
    assert!(d.answer(f, id, true, 10).is_none(), "the same guard as any");
    let theirs = d.ask(g, "Which one?", None, None, 0, 1_000).unwrap();
    assert!(!d.on(g).unwrap().ours);
    assert_eq!(d.say(g, theirs + 1, 5), None, "an old question");
    assert_eq!(d.say(g, theirs, 5), None, "not before it could be read");
    d.see(g, true, 0);
    d.explain(g, theirs, "10:00 to 17:00");
    assert_eq!(d.on(g).unwrap().details.as_deref(), Some("10:00 to 17:00"));
    assert_eq!(d.say(g, theirs, ANSWER_GUARD_MS), None, "past its time");
    let theirs = d.ask(g, "Which one?", None, None, 0, 10_000).err().map_or(0, |_| theirs);
    d.sweep(2_000, |_| true, |_| false);
    assert!(d.on(g).is_none() && theirs > 0);
    let theirs = d.ask(g, "Which one?", None, None, 3_000, 10_000).unwrap();
    d.see(g, true, 3_000);
    assert_eq!(d.say(g, theirs, 3_000 + ANSWER_GUARD_MS), Some(Ending::Said));
    assert!(d.on(g).is_none());
    assert_eq!(d.say(f, id, MAX_WAIT_SECS * 1000), None, "past its time");
}
