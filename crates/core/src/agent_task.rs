//! A task the person hands to their own agent from the command bar: what is kept of it on its
//! folder, how it can end, and the words Lointain says for each ending. Pure; nothing here knows
//! which agent ran it (`claude_code.rs` does), and the app holds the process (`app/src/agent_task.rs`).
//!
//! Lointain's words for an ending are its own and drawn unquoted. Anything the agent or its
//! program said is cleaned here ([`agent_block`], `agent_row::agent_text`) and drawn quoted.

use crate::agent_row::agent_text;

/// The longest task, in characters.
pub const MAX_TASK: usize = 2_000;
/// The longest full answer kept with a folder.
pub const MAX_FULL_ANSWER: usize = 4_000;
/// The longest line of a program's own words kept beside a failure.
pub const MAX_DETAIL: usize = 200;
/// The longest folder name made from a task.
pub const MAX_NAME: usize = 32;
/// The most requests that wait in a Space for its agent to be free.
pub const MAX_NEXT: usize = 5;
/// The longest a task works, not counting the time a question of its waits for the person.
pub const WORK_LIMIT_MS: u64 = 15 * 60 * 1000;

/// What a folder keeps of a task, beside the run's sentence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Task {
    /// What was asked and answered before, oldest first.
    pub turns: Vec<(String, String)>,
    /// The person's words.
    pub words: String,
    /// What the person added while it worked.
    pub added: Vec<String>,
    /// The one sentence it answered with, kept when the person keeps the folder.
    pub sentence: Option<String>,
    /// The agent's whole answer, when it says more than its one sentence.
    pub answer: Option<String>,
    /// Why it did not answer; `None` while it runs and when it did.
    pub outcome: Option<Outcome>,
    /// The agent's program's own line about a failure.
    pub detail: Option<String>,
}

impl Task {
    pub fn new(words: &str) -> Task {
        Task { words: clean_task(words), ..Task::default() }
    }

    /// The request as the agent is given it: the words, and what was added to them since.
    pub fn request(&self) -> String {
        self.added.iter().fold(self.words.clone(), |out, w| format!("{out}\nAdded later: {w}"))
    }

    /// Whether the answer says more than the one sentence a row shows, line breaks aside.
    pub fn has_more(&self) -> bool {
        let flat = |w: &str| w.split_whitespace().collect::<Vec<_>>().join(" ");
        self.answer.as_deref().is_some_and(|a| Some(flat(a)) != self.sentence.as_deref().map(flat))
    }
}

/// Why a task ended without an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    NotInstalled,
    NotSignedIn,
    PlanLimit,
    NoCredit,
    /// Its server has too much to do for a moment.
    Busy,
    Offline,
    Outdated,
    /// It did something of a kind this Lointain does not know.
    TooNew,
    /// The agent showed a tool that is not Lointain's.
    Unlocked,
    Crashed,
    Failed,
    Stopped,
    TimedOut,
    /// Lointain quit while it ran.
    Interrupted,
}

/// The one thing to do next that Lointain can do for the person, besides running it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Open the page that says how to install the program.
    Install,
    /// Hand over to the program's own sign-in.
    SignIn,
}

impl Outcome {
    pub const ALL: [Outcome; 14] = [
        Outcome::NotInstalled,
        Outcome::NotSignedIn,
        Outcome::PlanLimit,
        Outcome::NoCredit,
        Outcome::Busy,
        Outcome::Offline,
        Outcome::Outdated,
        Outcome::TooNew,
        Outcome::Unlocked,
        Outcome::Crashed,
        Outcome::Failed,
        Outcome::Stopped,
        Outcome::TimedOut,
        Outcome::Interrupted,
    ];

    /// The name it is saved under.
    pub fn code(self) -> &'static str {
        match self {
            Outcome::NotInstalled => "not_installed",
            Outcome::NotSignedIn => "not_signed_in",
            Outcome::PlanLimit => "plan_limit",
            Outcome::NoCredit => "no_credit",
            Outcome::Busy => "busy",
            Outcome::Offline => "offline",
            Outcome::Outdated => "outdated",
            Outcome::TooNew => "too_new",
            Outcome::Unlocked => "unlocked",
            Outcome::Crashed => "crashed",
            Outcome::Failed => "failed",
            Outcome::Stopped => "stopped",
            Outcome::TimedOut => "timed_out",
            Outcome::Interrupted => "interrupted",
        }
    }

    pub fn from_code(code: &str) -> Option<Outcome> {
        Outcome::ALL.into_iter().find(|o| o.code() == code)
    }

    /// What happened, in one sentence. The program is not named: its mark is beside the words.
    pub fn line(self) -> &'static str {
        match self {
            Outcome::NotInstalled => "Lointain could not find your agent on this Mac.",
            Outcome::NotSignedIn => "Your agent is not signed in.",
            Outcome::PlanLimit => "Your agent reached your plan’s limit.",
            Outcome::NoCredit => "The account your agent uses has no credit left.",
            Outcome::Offline => "Your agent could not reach its server.",
            Outcome::Outdated => "This version of your agent is too old for Lointain.",
            Outcome::TooNew => "This version of your agent is too new for Lointain.",
            Outcome::Busy => "Your agent’s server is busy.",
            Outcome::Unlocked => "Stopped: your agent had a tool that is not Lointain’s.",
            Outcome::Crashed => "Your agent stopped unexpectedly.",
            Outcome::Failed => "Your agent could not finish this.",
            Outcome::Stopped => "You stopped this.",
            Outcome::TimedOut => "Stopped after 15 minutes of work.",
            Outcome::Interrupted => "Lointain quit while your agent was working.",
        }
    }

    /// The one thing to do next, in one sentence.
    pub fn next(self) -> &'static str {
        match self {
            Outcome::NotInstalled => "Install it, then run this again.",
            Outcome::NotSignedIn => "Sign in, then run this again.",
            Outcome::PlanLimit => "Run this again when the limit resets.",
            Outcome::NoCredit => "Add credit to that account, then run this again.",
            Outcome::Offline => "Check your internet connection, then run this again.",
            Outcome::Outdated => "Run “claude update” in Terminal, then run this again.",
            Outcome::Unlocked => "Update it, then run this again.",
            Outcome::TooNew => "Update Lointain, then run this again.",
            Outcome::Busy => "Wait a minute, then run this again.",
            Outcome::Crashed | Outcome::Failed | Outcome::Interrupted => "Run this again.",
            Outcome::Stopped => "Run it again if you still want the answer.",
            Outcome::TimedOut => "Run it again, or ask for something smaller.",
        }
    }

    /// Whether it says something of the agent that ran, its program, account or server, that would
    /// not be so of another one.
    pub fn of_the_agent(self) -> bool {
        use Outcome::*;
        match self {
            NotInstalled | NotSignedIn | PlanLimit | NoCredit | Busy | Outdated | TooNew => true,
            Offline | Unlocked | Crashed | Failed | Stopped | TimedOut | Interrupted => false,
        }
    }

    pub fn fix(self) -> Option<Fix> {
        match self {
            Outcome::NotInstalled => Some(Fix::Install),
            Outcome::NotSignedIn => Some(Fix::SignIn),
            _ => None,
        }
    }
}

/// The person's words as they are handed over: no control characters, trimmed, capped.
pub fn clean_task(words: &str) -> String {
    one_line(words).chars().take(MAX_TASK).collect()
}

/// Whether `words` are more than a task may be. Such a task is not sent: its end may be the limit
/// the person set.
pub fn too_long(words: &str) -> bool {
    one_line(words).chars().count() > MAX_TASK
}

/// How long words are before they read as a request rather than a search, in columns.
const REQUEST_COLUMNS: usize = 36;

/// Whether `words` read as a request rather than a search: by their length alone, so in any
/// language. A letter of Chinese, Japanese or Korean says about twice as much as one of an
/// alphabet, and counts for two. An address never does.
pub fn reads_as_task(words: &str) -> bool {
    let wide = |c: char| matches!(c, '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{d7a3}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ff60}');
    let columns = words.trim().chars().take(REQUEST_COLUMNS).map(|c| 1 + usize::from(wide(c))).sum::<usize>();
    columns >= REQUEST_COLUMNS && !crate::url::is_address(words)
}

fn one_line(words: &str) -> String {
    words.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An agent's words of several lines as Lointain draws them: each line cleaned as one line is,
/// at most one empty line in a row, at most `max` characters in all (the last one `…` when cut).
pub fn agent_block(raw: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut len = 0usize;
    let mut blank = false;
    for line in raw.split(['\n', '\u{2028}', '\u{2029}']) {
        let room = max.saturating_sub(len);
        let clean = agent_text(line, max);
        if clean.is_empty() {
            blank = !out.is_empty();
            continue;
        }
        let sep = if out.is_empty() {
            ""
        } else if blank {
            "\n\n"
        } else {
            "\n"
        };
        let size = sep.len() + clean.chars().count();
        if size > room {
            let keep = room.saturating_sub(sep.len() + 1);
            if keep > 0 {
                out.push_str(sep);
                out.extend(clean.chars().take(keep));
            } else {
                while out.chars().count() + 1 > max {
                    out.pop();
                }
            }
            out = out.trim_end().to_string();
            out.push('…');
            return out;
        }
        out.push_str(sep);
        out.push_str(&clean);
        len += size;
        blank = false;
    }
    out
}

/// The first sentence of `words`, as a run's row can hold it.
pub fn first_sentence(words: &str) -> String {
    let flat = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = flat
        .char_indices()
        .find(|&(i, c)| matches!(c, '.' | '!' | '?') && flat[i + c.len_utf8()..].chars().next().is_none_or(char::is_whitespace) && (c != '.' || !abbreviates(&flat[..i])))
        .map_or(flat.len(), |(i, c)| i + c.len_utf8());
    agent_text(&flat[..end], crate::agent_row::MAX_RESULT)
}

/// Whether a full stop after `before` ends a short form or a list's number, not a sentence.
fn abbreviates(before: &str) -> bool {
    let word = before.rsplit(' ').next().unwrap_or_default();
    let list_number = !before.contains(' ') && word.chars().all(|c| c.is_ascii_digit());
    let initial = word.chars().count() == 1 && word.chars().all(char::is_uppercase);
    list_number || initial || ["Dr", "Mr", "Mrs", "Ms", "Mt", "St", "Prof", "No", "vs", "etc", "e.g", "i.e", "approx"].contains(&word)
}

/// The folder's name for a task: its first words, short.
pub fn folder_name(words: &str) -> String {
    let words = clean_task(words);
    let words = agent_text(&words, words.chars().count() + 1);
    if words.chars().count() <= MAX_NAME {
        return if words.is_empty() { "Task".into() } else { words };
    }
    let mut name = String::new();
    for word in words.split(' ') {
        if name.chars().count() + word.chars().count() + 1 > MAX_NAME - 1 {
            break;
        }
        if !name.is_empty() {
            name.push(' ');
        }
        name.push_str(word);
    }
    if name.is_empty() {
        name = words.chars().take(MAX_NAME - 1).collect();
    }
    name.push('…');
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_told_by_its_length_in_any_language() {
        for task in ["Find the last Sunday ferry to Morrowmere", "日曜日の最終フェリーを調べて時刻を教えて", "https://ferries.example/sunday summarize this"] {
            assert!(reads_as_task(task), "{task}");
        }
        for not in ["", "morrowmere ferry", "how tall is mont blanc", "最終フェリー", "https://ferries.example/sunday/timetable/winter-2026", "/Users/me/Ferries of the coast/Sunday timetable.pdf"] {
            assert!(!reads_as_task(not), "{not}");
        }
    }

    #[test]
    fn an_answer_has_more_only_when_it_says_more_than_its_sentence() {
        let mut t = Task::new("when is the last ferry");
        t.sentence = Some("It leaves at 17:45.".into());
        assert!(!t.has_more());
        t.answer = Some("It leaves\nat 17:45.".into());
        assert!(!t.has_more());
        t.answer = Some("It leaves at 17:45.\n\nThe one before is at 13:30.".into());
        assert!(t.has_more());
    }

    #[test]
    fn every_outcome_says_what_happened_and_one_thing_to_do_and_keeps_its_saved_name() {
        for o in Outcome::ALL {
            let line = o.line();
            assert!(line.ends_with('.'), "{line}");
            assert!(o.next().ends_with('.'), "{o:?}");
            assert_eq!(Outcome::from_code(o.code()), Some(o), "{o:?}");
        }
        assert_eq!(Outcome::from_code("from_a_later_build"), None);
        assert_eq!(Outcome::NotSignedIn.fix(), Some(Fix::SignIn));
        assert_eq!(Outcome::NotInstalled.fix(), Some(Fix::Install));
        assert_eq!(Outcome::Offline.fix(), None);
    }

    #[test]
    fn a_full_answer_keeps_its_lines_and_loses_what_could_mislead() {
        let raw = "First\u{202e} line\t here.\r\n\n\n\n- two\u{0007}\n   \n- three  ";
        assert_eq!(agent_block(raw, 500), "First line here.\n\n- two\n\n- three");
        assert_eq!(agent_block("", 500), "");
        assert_eq!(agent_block("\n\n a \n", 500), "a");
    }

    #[test]
    fn a_full_answer_is_never_longer_than_its_cap_and_says_it_was_cut() {
        assert_eq!(agent_block("hello\nworld", 0), "");
        for raw in ["word ".repeat(2000), "a\n".repeat(3000), "x".repeat(9000), "ab\n\ncd\n\nef".into()] {
            for max in [1, 2, 3, 5, 9, 40, MAX_FULL_ANSWER] {
                let out = agent_block(&raw, max);
                assert!(out.chars().count() <= max, "{max}: {} {out:?}", out.chars().count());
                if agent_block(&raw, 100_000).chars().count() > max {
                    assert!(out.ends_with('…'), "{max}: {out:?}");
                }
            }
        }
    }

    #[test]
    fn a_task_over_the_cap_is_known_before_it_is_cut() {
        let most = "word ".repeat(MAX_TASK / 5);
        assert!(!too_long(&most), "trailing space and all");
        assert!(too_long(&format!("{most}Do not buy anything.")));
    }

    #[test]
    fn an_answer_s_first_sentence_fits_the_row() {
        assert_eq!(first_sentence("The ferry leaves at 17:45. I checked twice."), "The ferry leaves at 17:45.");
        assert_eq!(first_sentence("No full stop here"), "No full stop here");
        assert_eq!(first_sentence("See http://a.example/b for it!\nMore."), "See http://a.example/b for it!");
        assert_eq!(first_sentence("これは答えです。 More"), "これは答えです。 More");
        for words in ["Dr. Smith's office opens at 9:00.", "The St. Malo ferry leaves at 17:45.", "1. The 9:10 ferry.", "J. K. Rowling wrote it."] {
            assert_eq!(first_sentence(&format!("{words} And more.")), words);
        }
        assert!(first_sentence(&"word ".repeat(100)).chars().count() <= crate::agent_row::MAX_RESULT);
    }

    #[test]
    fn a_folder_is_named_by_the_task_s_first_words() {
        assert_eq!(folder_name("Find the last ferry"), "Find the last ferry");
        assert_eq!(folder_name("  Find the last Sunday ferry to Morrowmere and tell me when it leaves "), "Find the last Sunday ferry to…");
        assert_eq!(folder_name(&"a".repeat(80)), format!("{}…", "a".repeat(31)));
        assert_eq!(folder_name("\n\t "), "Task");
        for words in ["é ".repeat(50), "𝔘".repeat(90)] {
            assert!(folder_name(&words).chars().count() <= MAX_NAME);
        }
    }

    #[test]
    fn a_task_is_one_line_without_control_characters_and_capped() {
        assert_eq!(clean_task(" a\n\tb\u{1b}[31m  c "), "a b[31m c");
        assert_eq!(clean_task(&"x".repeat(5000)).len(), MAX_TASK);
    }
}
