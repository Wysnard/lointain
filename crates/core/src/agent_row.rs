//! What an agent run's folder row says: the agent's words made safe to draw, Lointain's own line
//! about what its tabs are doing, the time since it started, and the one question a run may have
//! open. All of it is memory only and pure; the app holds the sockets and draws the rows.
//!
//! Agent text may come from a web page, so it is one line, capped, and without control or
//! direction characters ([`agent_text`]), and it is always drawn quoted after the agent's name
//! ([`quoted`]). Lointain's own lines ([`observed`]) carry no quotes.

use std::collections::BTreeMap;

use crate::model::FolderId;

/// The longest step an agent may say, in characters.
pub const MAX_STEP: usize = 80;
/// The longest question.
pub const MAX_QUESTION: usize = 100;
/// The longest label of an answer button.
pub const MAX_ANSWER: usize = 24;
/// The longest sentence a run hands back with.
pub const MAX_RESULT: usize = 160;

/// How long `folders ask` waits for an answer unless `--wait` says otherwise.
pub const DEFAULT_WAIT_SECS: u64 = 30 * 60;
/// The longest `--wait`: no command waits without an end.
pub const MAX_WAIT_SECS: u64 = 24 * 60 * 60;

/// How long a question takes no answer once the person can see its buttons. They appear where the
/// folder's tabs were a moment before, so a press already on its way must not answer words nobody
/// has read, however long the question waited out of sight.
pub const ANSWER_GUARD_MS: u64 = 1500;
/// How long after a run's last page command its row still says what that command was doing.
pub const ACTIVITY_MS: u64 = 15_000;

// ---- The agent's words --------------------------------------------------------------------------

/// Characters that are invisible or turn text round: dropped from anything an agent says.
fn hidden(c: char) -> bool {
    matches!(c,
        '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
        | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{feff}'
        | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// A combining mark from the blocks used to stack text out of its line.
fn combining(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

/// `raw` as Lointain draws an agent's words: one line, at most `max` characters (the last one `…`
/// when cut), no control, invisible or direction characters, no tall stacks of accents. Plain
/// text: nothing here is ever read as a link or markup.
pub fn agent_text(raw: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let (mut len, mut marks, mut space) = (0usize, 0usize, false);
    // A wall of text is cut long before the end of it is looked at.
    for c in raw.chars().take(max.saturating_mul(8)) {
        if c.is_whitespace() || matches!(c, '\u{2028}' | '\u{2029}') {
            space = !out.is_empty();
            continue;
        }
        if c.is_control() || hidden(c) {
            continue;
        }
        marks = if combining(c) { marks + 1 } else { 0 };
        if marks > 2 {
            continue;
        }
        let add = 1 + usize::from(space);
        if len + add > max {
            // Room for the mark that says it was cut.
            while len + 1 > max {
                out.pop();
                len -= 1;
            }
            out = out.trim_end().to_string();
            out.push('…');
            return out;
        }
        if space {
            out.push(' ');
        }
        out.push(c);
        len += add;
        space = false;
    }
    out
}

/// The makers of agents whose mark Lointain draws in place of their name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Claude,
    Codex,
}

/// Whose agent runs under `name`; `None` for a name Lointain has no mark for.
pub fn provider(name: &str) -> Option<Provider> {
    match name.trim().to_lowercase().as_str() {
        "claude" | "claude code" | "claude-code" => Some(Provider::Claude),
        "codex" | "codex cli" | "openai codex" => Some(Provider::Codex),
        _ => None,
    }
}

/// What Lointain's sentences call the agent that runs under `name`. One with a mark is never named:
/// its mark says which it is. Any other keeps the name it gave.
pub fn called(name: &str) -> &str {
    if provider(name).is_some() { YOUR_AGENT } else { name }
}

/// [`called`] in the middle of a sentence.
pub fn called_within(name: &str) -> &str {
    if provider(name).is_some() { "your agent" } else { name }
}

/// The agent in Lointain's own sentences.
pub const YOUR_AGENT: &str = "Your agent";

/// The agent's words as a row shows them, after what it is called: `Your agent: “checking dates”`.
pub fn quoted(agent: &str, verb: &str, words: &str) -> String {
    format!("{agent}{verb}: “{words}”")
}

// ---- Lointain's own line ------------------------------------------------------------------------

/// What a run's last page command did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Open,
    Read,
    Click,
    Type,
    Scroll,
    Wait,
}

impl Verb {
    fn words(self) -> &'static str {
        match self {
            Verb::Open => "is opening",
            Verb::Read => "is reading",
            Verb::Click => "is clicking on",
            Verb::Type => "is typing on",
            Verb::Scroll => "is scrolling",
            Verb::Wait => "is waiting for",
        }
    }
}

/// What a run's tabs are really doing, when the agent has said nothing: a page still loading, else
/// its last page command while that is recent, else what it has open. `host` names the page each
/// is about (empty for a page with no host).
pub fn observed(agent: &str, loading: Option<&str>, last: Option<(Verb, &str, u64)>, tabs: usize, newest: Option<&str>) -> String {
    let on = |h: &str| if h.is_empty() { "a page".to_string() } else { h.to_string() };
    if let Some(h) = loading {
        return format!("{agent} is opening {}", on(h));
    }
    if let Some((verb, h, age)) = last
        && age < ACTIVITY_MS
    {
        return format!("{agent} {} {}", verb.words(), on(h));
    }
    match (tabs, newest) {
        (0, _) => format!("{agent} has no tabs yet"),
        (1, Some(h)) => format!("{agent} has {} open", on(h)),
        (n, _) => format!("{agent} has {n} tabs open"),
    }
}

/// The line of a handed-back run that carried no sentence.
pub fn handed_back(tabs: usize) -> String {
    match tabs {
        0 => "It is done, and left no tabs".into(),
        1 => "It is done, and left 1 tab".into(),
        n => format!("It is done, and left {n} tabs"),
    }
}

// ---- The time since a run started ----------------------------------------------------------------

/// Under this long the seconds show; after it, whole minutes: a clock that ticks over a page draws
/// the eye, and a long run redraws once a minute.
const SECONDS_FOR_MS: u64 = 60 * 1000;

/// `12 s`, `3 min`, `1 h 5 min`.
pub fn elapsed(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..=59 => format!("{s} s"),
        60..=3599 => format!("{} min", s / 60),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

/// How long until [`elapsed`] says something else: the row redraws then, and not before.
pub fn elapsed_changes_in(ms: u64) -> u64 {
    let step = if ms < SECONDS_FOR_MS { 1000 } else { 60_000 };
    step - ms % step
}

// ---- The one question a run may have open --------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// Never used twice: a press on an old button reaches nothing.
    pub id: u64,
    pub text: String,
    pub yes: String,
    pub no: String,
    pub asked_ms: u64,
    /// Since when its buttons have been on screen; none while they are not.
    pub seen_ms: Option<u64>,
    pub deadline_ms: u64,
    /// Lointain asks, about a press it holds: its own words, drawn unquoted.
    pub ours: bool,
    /// Ours, and what it holds would send something out, where the others would press something.
    pub sends: bool,
    /// What there is to decide on: the agent's words, or for a question of ours the price on the
    /// page, or exactly what would be sent.
    pub details: Option<String>,
}

/// How a question ended. Each open question gets exactly one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The person pressed a button: `true` for the first.
    Answered(bool),
    /// The person typed something else.
    Said,
    /// The run was stopped or handed back, or its folder kept, let go or removed.
    RunOver,
    TimedOut,
    /// The command that asked is no longer there to hear.
    CallerGone,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskRefused {
    AlreadyOpen,
    Empty,
    /// The question, or a button's label, would have to be cut: nobody is asked to answer words
    /// they cannot read.
    TooLong,
}

impl Question {
    /// Whether a press answers it: its buttons have been on screen long enough.
    pub fn armed(&self, now_ms: u64) -> bool {
        self.seen_ms.is_some_and(|at| now_ms >= at.saturating_add(ANSWER_GUARD_MS))
    }
}

/// The open questions, one per run at most.
#[derive(Clone, Debug, Default)]
pub struct Desk {
    issued: u64,
    open: BTreeMap<FolderId, Question>,
}

/// An answer button's label: the agent's, unless it gave none or one of Lointain's own verbs.
fn answer_label(given: Option<&str>, default: &str) -> String {
    let label = agent_text(given.unwrap_or_default(), MAX_ANSWER);
    let ours = ["keep", "let go", "close", "delete"].iter().any(|w| label.eq_ignore_ascii_case(w));
    if label.is_empty() || ours { default.to_string() } else { label }
}

impl Desk {
    /// Opens a question on the run over `fid`, to be answered within `wait_ms`.
    pub fn ask(&mut self, fid: FolderId, text: &str, yes: Option<&str>, no: Option<&str>, now_ms: u64, wait_ms: u64) -> Result<u64, AskRefused> {
        let cut = |words: &str, max: usize| agent_text(words, max + 1).chars().count() > max;
        if cut(text, MAX_QUESTION) || [yes, no].into_iter().flatten().any(|w| cut(w, MAX_ANSWER)) {
            return Err(AskRefused::TooLong);
        }
        let text = agent_text(text, MAX_QUESTION);
        if text.is_empty() {
            return Err(AskRefused::Empty);
        }
        if self.open.contains_key(&fid) {
            return Err(AskRefused::AlreadyOpen);
        }
        self.issued += 1;
        let (yes, no) = (answer_label(yes, "Yes"), answer_label(no, "No"));
        let deadline_ms = now_ms.saturating_add(wait_ms.min(MAX_WAIT_SECS * 1000));
        self.open.insert(fid, Question { id: self.issued, text, yes, no, asked_ms: now_ms, seen_ms: None, deadline_ms, ours: false, sends: false, details: None });
        Ok(self.issued)
    }

    /// Says under question `id` what there is to decide on.
    pub fn explain(&mut self, fid: FolderId, id: u64, details: &str) {
        let details = agent_text(details, MAX_RESULT);
        if let Some(q) = self.open.get_mut(&fid).filter(|q| q.id == id && !details.is_empty()) {
            q.details = Some(details);
        }
    }

    /// Lointain's own question on the run over `fid`, about a press it holds, or with `sends` about
    /// something that would be sent out. `None` while the run has another open.
    pub fn hold(&mut self, fid: FolderId, text: &str, yes: &str, no: &str, sends: bool, now_ms: u64) -> Option<u64> {
        let id = self.ask(fid, text, Some(yes), Some(no), now_ms, MAX_WAIT_SECS * 1000).ok()?;
        let q = self.open.get_mut(&fid)?;
        (q.ours, q.sends) = (true, sends);
        Some(id)
    }

    /// The person typed an answer to question `id` instead of pressing one. The same guard: words
    /// on their way when it came up were meant for something else.
    pub fn say(&mut self, fid: FolderId, id: u64, now_ms: u64) -> Option<Ending> {
        self.open.get(&fid).filter(|q| q.id == id && q.armed(now_ms) && now_ms < q.deadline_ms)?;
        self.open.remove(&fid);
        Some(Ending::Said)
    }

    /// The person pressed an answer of question `id`. Nothing happens for an old id, in a
    /// question's first moment, or past its deadline.
    pub fn answer(&mut self, fid: FolderId, id: u64, yes: bool, now_ms: u64) -> Option<Ending> {
        let q = self.open.get(&fid)?;
        if q.id != id || !q.armed(now_ms) || now_ms >= q.deadline_ms {
            return None;
        }
        self.open.remove(&fid);
        Some(Ending::Answered(yes))
    }

    /// Whether the buttons of the question on `fid` are on screen now: its wait starts when they
    /// come into view, and starts over if they leave it.
    pub fn see(&mut self, fid: FolderId, on_screen: bool, now_ms: u64) {
        if let Some(q) = self.open.get_mut(&fid) {
            q.seen_ms = on_screen.then(|| q.seen_ms.unwrap_or(now_ms));
        }
    }

    /// Ends every question whose run is over (`alive` says which are not), whose caller has
    /// gone, or whose time is up.
    pub fn sweep(&mut self, now_ms: u64, alive: impl Fn(FolderId) -> bool, gone: impl Fn(u64) -> bool) -> Vec<(u64, Ending)> {
        let mut ended = vec![];
        self.open.retain(|&fid, q| {
            let why = if !alive(fid) {
                Ending::RunOver
            } else if gone(q.id) {
                Ending::CallerGone
            } else if now_ms >= q.deadline_ms {
                Ending::TimedOut
            } else {
                return true;
            };
            ended.push((q.id, why));
            false
        });
        ended
    }

    /// Lointain is quitting: every question ends.
    pub fn quit(&mut self) -> Vec<(u64, Ending)> {
        std::mem::take(&mut self.open).into_values().map(|q| (q.id, Ending::Quit)).collect()
    }

    pub fn on(&self, fid: FolderId) -> Option<&Question> {
        self.open.get(&fid)
    }

    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    /// The folders with a question open.
    pub fn folders(&self) -> impl Iterator<Item = FolderId> + '_ {
        self.open.keys().copied()
    }

    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.open.values().map(|q| q.deadline_ms).min()
    }
}

#[cfg(test)]
mod tests;
