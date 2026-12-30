//! Agent tokens. A run reaches the pages it opened in its folder. A task from the bar also reaches
//! the web pages open in the Space the person asked in.
//!
//! Starting an agent run (`lointain folders new <name> --agent <who>`) makes a Regular folder
//! owned by that run and hands back a token, 256 random bits from the OS (the app draws them;
//! this module only keeps and checks them, so it stays pure and tested). Every agent step presents
//! the token: it reaches its own folder and the tabs in it, never another folder, the person's,
//! another run's, or a tab outside its folder. A token lives in memory only (never in the saved
//! session or a log) and dies when its run is over: handed back, stopped, kept or let go by the
//! person, or the browser quitting.

use std::collections::{BTreeMap, BTreeSet};

use crate::agent_egress::EgressGuard;
use crate::agent_row::Verb;
use crate::model::{Browser, FolderId, TabId};

/// What a refused agent step answers, whatever the reason: it never says whether a folder or a
/// tab exists, or whether the token was ever good.
pub const REFUSED: &str = "this run token does not reach that (wrong or expired token, or a folder or tab outside its run)";

/// What a request answers when its shape is outside any agent run's reach, whatever the token
/// (so it says nothing about the token either).
pub const AGENT_REACH: &str =
    "an agent run's token reaches only `folders open|tabs|say|ask|done|stop` and page commands with --tab <one of its folder's tabs>";

/// What an agent may open: web pages, never Lointain's or Chromium's own.
pub const AGENT_ADDRESSES: &str = "an agent run opens web pages only (http, https or about:blank)";

/// The most tabs one run may hold in its folder.
pub const MAX_RUN_TABS: usize = 100;

/// Whether an agent may load `url`: web pages only.
pub fn may_visit(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with("http://") || u.starts_with("https://") || u == "about:blank"
}

/// The live runs: token (hex) to the folder it owns. Not saved anywhere.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Runs {
    tokens: BTreeMap<String, FolderId>,
    /// The tasks from the bar, with the Space whose pages each may use.
    spaces: BTreeMap<FolderId, crate::SpaceId>,
    /// The tabs each run opened itself (its `folders open`, the tabs its pages opened): the only
    /// tabs it reaches. A tab the person drags into the folder stays the person's.
    opened: BTreeMap<FolderId, BTreeSet<TabId>>,
    /// What each run's row says about it.
    logs: BTreeMap<FolderId, RunLog>,
    /// Cross-origin data-leak taint state per live run.
    egress: BTreeMap<FolderId, EgressGuard>,
}

/// What a live run's row is drawn from, besides its tabs: when it started, what it last said it
/// was doing, and its last page command. Times are the app's clock in milliseconds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunLog {
    pub started_ms: i64,
    pub said: Option<String>,
    pub last: Option<(Verb, TabId, u64)>,
    /// The pages it used, in the order it first did, with what it did there last.
    pub pages: Vec<Visit>,
}

/// What a run did on one page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    pub tab: TabId,
    pub verb: Verb,
    /// What it said while it was there.
    pub said: Option<String>,
}

impl RunLog {
    /// The run did `verb` on `tab`, at `now_ms`.
    pub fn did(&mut self, verb: Verb, tab: TabId, now_ms: u64) {
        self.last = Some((verb, tab, now_ms));
        match self.pages.iter_mut().find(|v| v.tab == tab) {
            Some(v) => v.verb = verb,
            None => self.pages.push(Visit { tab, verb, said: None }),
        }
    }

    /// The run said `words`: they are about the page it is on.
    pub fn say(&mut self, words: Option<String>) {
        if let Some((_, tab, _)) = self.last
            && let Some(v) = self.pages.iter_mut().find(|v| v.tab == tab)
            && words.is_some()
        {
            v.said.clone_from(&words);
        }
        self.said = words;
    }
}

/// Prints the folders only: a token must never reach a log through `{:?}`.
impl std::fmt::Debug for Runs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runs").field("folders", &self.tokens.values().collect::<Vec<_>>()).finish_non_exhaustive()
    }
}

impl Runs {
    /// Registers a run over folder `fid` with `secret` (fresh OS randomness, at least 16 bytes)
    /// and returns its token. A folder has one run: an older token for it stops working.
    pub fn start(&mut self, fid: FolderId, secret: &[u8]) -> String {
        assert!(secret.len() >= 16, "a run token needs at least 128 random bits");
        let token: String = secret.iter().map(|b| format!("{b:02x}")).collect();
        self.tokens.retain(|_, f| *f != fid);
        self.spaces.remove(&fid);
        self.tokens.insert(token.clone(), fid);
        self.opened.insert(fid, BTreeSet::new());
        self.logs.insert(fid, RunLog::default());
        self.egress.insert(fid, EgressGuard::default());
        token
    }

    /// Records that the run over folder `fid` opened tab `tab` (nothing when no run is live).
    pub fn opened(&mut self, fid: FolderId, tab: TabId) {
        if let Some(tabs) = self.opened.get_mut(&fid) {
            tabs.insert(tab);
        }
    }

    /// The log of the run over folder `fid`, while it is live.
    pub fn log(&self, fid: FolderId) -> Option<&RunLog> {
        self.logs.get(&fid)
    }

    pub fn log_mut(&mut self, fid: FolderId) -> Option<&mut RunLog> {
        self.logs.get_mut(&fid)
    }

    /// Cross-origin egress guard for the live run over `fid`.
    pub fn egress(&self, fid: FolderId) -> Option<&EgressGuard> {
        self.egress.get(&fid)
    }

    pub fn egress_mut(&mut self, fid: FolderId) -> Option<&mut EgressGuard> {
        self.egress.get_mut(&fid)
    }

    /// True when `tab` was opened by the run itself (not one of the person's pre-existing tabs).
    pub fn is_own_tab(&self, fid: FolderId, tab: TabId) -> bool {
        self.opened.get(&fid).is_some_and(|tabs| tabs.contains(&tab))
    }

    /// The tabs the run over `fid` opened itself.
    pub fn tabs_of(&self, fid: FolderId) -> impl Iterator<Item = TabId> + '_ {
        self.opened.get(&fid).into_iter().flatten().copied()
    }

    /// `words` without any live token in it: an agent that says its own token by mistake must not
    /// put it on screen or into the saved session.
    pub fn scrub(&self, words: &str) -> String {
        self.tokens.keys().fold(words.to_string(), |out, t| without_token(&out, t))
    }

    /// The folder `token` may act on, if the token is live and its run still owns a running
    /// folder in a normal space. A run whose folder was handed back, kept, let go, archived or
    /// moved into private browsing reaches nothing.
    pub fn folder(&self, token: &str, b: &Browser) -> Option<FolderId> {
        // Compare every stored token in full, so timing does not tell how much of one matched.
        let mut found = None;
        for (t, f) in &self.tokens {
            if same(t.as_bytes(), token.trim().as_bytes()) {
                found = Some(*f);
            }
        }
        let fid = found?;
        let sp = b.space(b.folder_space(fid)?)?;
        let f = sp.folder(fid)?;
        if self.spaces.get(&fid).is_some_and(|&space| space != sp.id) {
            return None;
        }
        (!sp.private && f.agent_running()).then_some(fid)
    }

    /// The run over `fid` may also use the web pages open in `space`.
    pub fn bind_space(&mut self, fid: FolderId, space: crate::SpaceId) {
        self.spaces.insert(fid, space);
    }

    pub fn accessible(&self, fid: FolderId, tab: TabId, b: &Browser) -> bool {
        if let Some(&space) = self.spaces.get(&fid) {
            return b.tab(tab).is_some_and(|t| t.open && t.space == space && may_visit(&t.url));
        }
        self.opened.get(&fid).is_some_and(|t| t.contains(&tab))
            && b.folder_space(fid).and_then(|s| b.space(s)).and_then(|s| s.folder(fid)).is_some_and(|f| f.tabs.contains(&tab))
    }

    /// Whether `token` may act on tab `tab`: a live run, the tab is in its folder, and the run
    /// opened it (a tab the person put there is not the agent's).
    pub fn reaches_tab(&self, token: &str, tab: TabId, b: &Browser) -> bool {
        self.folder(token, b).is_some_and(|fid| self.accessible(fid, tab, b))
    }

    /// Ends the run over folder `fid` (handed back, stopped, or taken over by the person).
    pub fn end(&mut self, fid: FolderId) {
        self.tokens.retain(|_, f| *f != fid);
        self.spaces.remove(&fid);
        self.opened.remove(&fid);
        self.logs.remove(&fid);
        self.egress.remove(&fid);
    }

    /// Forgets every token whose run is over in `b` (the folder is gone, handed back or kept).
    pub fn prune(&mut self, b: &Browser) {
        self.tokens.retain(|_, fid| b.folder_space(*fid).and_then(|s| b.space(s)).and_then(|s| s.folder(*fid)).is_some_and(|f| f.agent_running()));
        let live: BTreeSet<FolderId> = self.tokens.values().copied().collect();
        self.spaces.retain(|fid, _| live.contains(fid));
        self.opened.retain(|fid, _| live.contains(fid));
        self.logs.retain(|fid, _| live.contains(fid));
        self.egress.retain(|fid, _| live.contains(fid));
    }

    /// Whether a live token runs folder `fid`.
    pub fn owns(&self, fid: FolderId) -> bool {
        self.tokens.values().any(|f| *f == fid)
    }

    /// Hands back every folder in `b` that shows a run going with no live token behind it (one
    /// brought back by an Undo, a restore or an archive), so it waits for the person, as a
    /// session restored after a quit does. Returns whether anything changed.
    pub fn settle(&self, b: &mut Browser) -> bool {
        let any = b.spaces.iter().any(|sp| sp.folders.iter().any(|f| f.agent_running() && !self.owns(f.id)));
        if !any {
            return false;
        }
        let orphans: Vec<(crate::model::SpaceId, FolderId)> = b
            .spaces
            .iter()
            .flat_map(|sp| sp.folders.iter().filter(|f| f.agent_running() && !self.owns(f.id)).map(move |f| (sp.id, f.id)))
            .collect();
        for &(sp, fid) in &orphans {
            let _ = b.hand_back_folder(sp, fid);
        }
        !orphans.is_empty()
    }

    /// The folders with live runs.
    pub fn folders(&self) -> impl Iterator<Item = FolderId> + '_ {
        self.tokens.values().copied()
    }

    /// How many runs are live.
    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }
}

/// `words` with every appearance of `token` replaced by `…` (`lointain mcp` also uses it on what
/// it hands an agent).
pub fn without_token(words: &str, token: &str) -> String {
    let mut out = words.to_string();
    while let Some((from, to)) = find_token(&out, token) {
        out.replace_range(from..to, "…");
    }
    out
}

/// Equal in constant time for equal lengths.
fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Where `token` stands in `words`, whatever is wedged between its characters: only ASCII
/// letters and digits are compared, so an invisible character, an accent mark or a space, which
/// drawing the words would drop or hide, does not carry a token past. Byte range in `words`.
fn find_token(words: &str, token: &str) -> Option<(usize, usize)> {
    let kept: Vec<(usize, char)> = words.char_indices().filter(|(_, c)| c.is_ascii_alphanumeric()).collect();
    let compact: String = kept.iter().map(|(_, c)| c.to_ascii_lowercase()).collect();
    let at = compact.find(&token.to_ascii_lowercase()).filter(|_| !token.is_empty())?;
    let end = kept[at + token.len() - 1].0 + 1;
    Some((kept[at].0, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Section;

    fn secret(n: u8) -> [u8; 32] {
        [n; 32]
    }

    /// A run: its folder, its token, its one tab.
    type Run = (FolderId, String, TabId);

    /// A person's folder, and two agent runs with one tab each.
    fn two_runs() -> (Browser, Runs, Run, Run, (FolderId, TabId)) {
        let mut b = Browser::default();
        let s = b.active_space;
        let mine = b.new_tab(s, "https://mine.example").unwrap();
        let person = b.create_folder(s, "Mine", Section::Regular, &[mine]).unwrap();
        let mut runs = Runs::default();
        let fa = b.create_agent_folder(s, "A", "claude").unwrap();
        let ta = b.new_tab_in_folder(s, fa, "https://a.example").unwrap();
        let fb = b.create_agent_folder(s, "B", "codex").unwrap();
        let tb = b.new_tab_in_folder(s, fb, "https://b.example").unwrap();
        let ka = runs.start(fa, &secret(0xab));
        let kb = runs.start(fb, &secret(0xcd));
        runs.opened(fa, ta);
        runs.opened(fb, tb);
        (b, runs, (fa, ka, ta), (fb, kb, tb), (person, mine))
    }

    #[test]
    fn a_task_from_the_bar_reaches_its_space_s_web_pages_and_the_space_is_checked_each_time() {
        let (mut b, mut runs, (fid, token, _), (_, other, _), (_, page)) = two_runs();
        let space = b.active_space;
        let ours = b.new_tab(space, "lointain://settings").unwrap();
        runs.bind_space(fid, space);
        assert!(runs.reaches_tab(&token, page, &b));
        assert!(!runs.reaches_tab(&other, page, &b), "only the task the person asked here");
        assert!(!runs.reaches_tab(&token, ours, &b), "web pages only");
        let away = b.new_space_background("Away");
        b.move_tab_to_space(page, away).unwrap();
        assert!(!runs.reaches_tab(&token, page, &b));
        runs.end(fid);
        assert!(runs.folder(&token, &b).is_none());
    }

    #[test]
    fn a_run_keeps_what_it_did_and_said_on_each_page() {
        let mut log = RunLog::default();
        log.say(Some("starting".into()));
        assert!(log.pages.is_empty(), "about no page yet");
        log.did(Verb::Open, TabId(1), 10);
        log.did(Verb::Read, TabId(1), 20);
        log.say(Some("£320".into()));
        log.did(Verb::Read, TabId(2), 30);
        log.say(None);
        assert_eq!(log.pages, [Visit { tab: TabId(1), verb: Verb::Read, said: Some("£320".into()) }, Visit { tab: TabId(2), verb: Verb::Read, said: None }]);
    }

    #[test]
    fn a_token_is_long_random_hex_and_reaches_only_its_own_folder() {
        let (b, runs, (fa, ka, ta), (fb, kb, tb), (person, mine)) = two_runs();
        assert_eq!(ka.len(), 64, "256 bits as hex");
        assert_ne!(ka, kb);
        assert_eq!(runs.folder(&ka, &b), Some(fa));
        assert_eq!(runs.folder(&kb, &b), Some(fb));
        assert_ne!(runs.folder(&ka, &b), Some(person), "never the person's folder");
        assert!(runs.reaches_tab(&ka, ta, &b));
        assert!(!runs.reaches_tab(&ka, tb, &b), "not another run's tab");
        assert!(!runs.reaches_tab(&ka, mine, &b), "not the person's tab");
        assert!(!runs.reaches_tab(&ka, TabId(9_999), &b), "not a tab that does not exist");
    }

    #[test]
    fn a_wrong_missing_or_altered_token_reaches_nothing() {
        let (b, runs, (_, ka, ta), _, _) = two_runs();
        for bad in ["", "nope", &ka[..63], &format!("{ka}0"), &ka.to_uppercase(), &"0".repeat(64)] {
            assert_eq!(runs.folder(bad, &b), None, "{bad:?}");
            assert!(!runs.reaches_tab(bad, ta, &b), "{bad:?}");
        }
    }

    #[test]
    fn a_run_handed_back_kept_let_go_or_restarted_loses_its_token() {
        let (mut b, mut runs, (fa, ka, _), (fb, kb, _), _) = two_runs();
        let s = b.active_space;
        b.hand_back_folder(s, fa).unwrap();
        assert_eq!(runs.folder(&ka, &b), None, "handed back: over");
        b.convert_folder(s, fb, Section::Kept).unwrap();
        assert_eq!(runs.folder(&kb, &b), None, "kept by the person: over");
        runs.prune(&b);
        assert!(runs.is_empty());
        // A new run on a fresh folder works; a token for a folder let go reaches nothing.
        let fc = b.create_agent_folder(s, "C", "claude").unwrap();
        let kc = runs.start(fc, &secret(3));
        b.remove_folder_and_tabs(s, fc).unwrap();
        assert_eq!(runs.folder(&kc, &b), None);
        // A restart: runs live in memory only, so a fresh registry knows no token.
        assert_eq!(Runs::default().folder(&kc, &b), None);
    }

    #[test]
    fn starting_a_run_again_on_a_folder_retires_its_older_token() {
        let (b, mut runs, (fa, ka, _), _, _) = two_runs();
        let again = runs.start(fa, &secret(9));
        assert_eq!(runs.folder(&ka, &b), None);
        assert_eq!(runs.folder(&again, &b), Some(fa));
        let mut ended = runs.clone();
        ended.end(fa);
        assert_eq!(ended.folder(&again, &b), None);
    }

    #[test]
    fn a_run_never_comes_back_from_an_archive_or_a_snapshot_still_going() {
        let (mut b, mut runs, (fa, ka, _), (fb, _, _), _) = two_runs();
        let s = b.active_space;
        // A folder archived while its agent works comes back waiting, and its token is dead.
        b.archive_folder(s, fa, 1).unwrap();
        let id = b.archived_folders.last().unwrap().id;
        let (_, back, _) = b.restore_archived_folder(id, s).unwrap();
        assert!(b.space(s).unwrap().folder(back).unwrap().owner.as_ref().is_some_and(|o| o.done));
        assert_eq!(runs.folder(&ka, &b), None);
        // A whole space archived and restored: its running folder comes back waiting.
        let other = b.new_space_background("Other");
        let fc = b.create_agent_folder(other, "C", "claude").unwrap();
        b.new_tab_in_folder(other, fc, "https://c.example").unwrap();
        let (archive, _, _) = b.archive_space(other, 1).unwrap();
        let restored = b.restore_archived_space_at(archive, None, true).unwrap();
        let c = b.space(restored).unwrap().folders.iter().find(|f| f.name == "C").unwrap();
        assert!(c.owner.as_ref().is_some_and(|o| o.done), "{:?}", c.owner);
        // A snapshot taken while a run went on (an Undo of something else) is settled.
        runs.end(fb);
        assert!(runs.settle(&mut b));
        assert!(b.space(s).unwrap().folder(fb).unwrap().owner.as_ref().is_some_and(|o| o.done));
        assert!(!runs.settle(&mut b), "nothing left to settle");
    }

    #[test]
    fn a_tab_the_person_puts_in_the_folder_stays_theirs() {
        let (mut b, mut runs, (fa, ka, ta), _, (_, mine)) = two_runs();
        let s = b.active_space;
        // The person drags their own tab into the agent's folder.
        b.place_tab_at(mine, s, crate::model::Placement::Folder(fa), 1).unwrap();
        assert!(b.space(s).unwrap().folder(fa).unwrap().tabs.contains(&mine));
        assert!(!runs.reaches_tab(&ka, mine, &b), "the person's tab, though in the folder");
        assert!(runs.reaches_tab(&ka, ta, &b), "the run's own tab");
        // Recording is for live runs only.
        runs.end(fa);
        runs.opened(fa, mine);
        assert!(!runs.reaches_tab(&ka, mine, &b));
    }

    #[test]
    fn debug_never_prints_a_token() {
        let (_, runs, (_, ka, _), (_, kb, _), _) = two_runs();
        let shown = format!("{runs:?}");
        assert!(!shown.contains(&ka) && !shown.contains(&kb), "{shown}");
    }

    #[test]
    fn a_token_is_found_whatever_is_wedged_into_it() {
        let mut b = Browser::new_profile();
        let sp = b.active_space;
        let fid = b.create_agent_folder(sp, "F", "claude").unwrap();
        let mut runs = Runs::default();
        let token = runs.start(fid, &[0xab; 32]);
        let (a, z) = token.split_at(32);
        for wedge in ["", "\u{200b}", "\u{ad}", "\u{2060}", "\u{34f}", " ", "-\n"] {
            let out = runs.scrub(&format!("key {a}{wedge}{z}, done"));
            assert_eq!(out, "key …, done", "{wedge:?}");
        }
        assert_eq!(runs.scrub(&format!("é {} é", token.to_uppercase())), "é … é");
        assert_eq!(runs.scrub("abab is not a token"), "abab is not a token");
    }

    #[test]
    fn a_runs_log_starts_with_it_and_ends_with_it_and_never_holds_a_token() {
        let (mut b, mut runs, (fa, ka, ta), (fb, kb, _), _) = two_runs();
        assert_eq!(runs.log(fa), Some(&RunLog::default()));
        runs.log_mut(fa).unwrap().said = Some("reading".into());
        assert_eq!(runs.tabs_of(fa).collect::<Vec<_>>(), [ta]);
        let said = format!("using {ka} and {} now", kb.to_uppercase());
        assert_eq!(runs.scrub(&said), "using … and … now");
        assert_eq!(runs.scrub("plain words"), "plain words");
        runs.end(fa);
        assert_eq!(runs.log(fa), None);
        let s = b.active_space;
        b.hand_back_folder(s, fb).unwrap();
        runs.prune(&b);
        assert_eq!(runs.log(fb), None);
    }

    #[test]
    fn agents_open_web_pages_only() {
        for ok in ["https://a.example", "http://a.example/x", "about:blank", " HTTPS://A.example"] {
            assert!(may_visit(ok), "{ok}");
        }
        for no in ["lointain://settings", "chrome://extensions", "file:///etc/passwd", "javascript:alert(1)", "data:text/html,x", "devtools://x"] {
            assert!(!may_visit(no), "{no}");
        }
    }

    #[test]
    #[should_panic(expected = "128 random bits")]
    fn a_short_secret_is_refused() {
        Runs::default().start(FolderId(1), &[1, 2, 3]);
    }
}
