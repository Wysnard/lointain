//! Browsing history on disk: `history.db`, a SQLite file with every page visited and every visit.
//!
//! One thread owns the connection. The UI tells it what changed, asks it questions
//! ([`HistoryStore::ask`]) whose answers a later frame takes, and never waits for it, except to
//! read the list at start ([`State::use_history`]) and for the last write at quit
//! ([`HistoryStore::close`]). [`State::history`] is the newest [`session::HISTORY_CAP`] pages, for
//! the bar; the History tab reads the database. The methods here change both,
//! and are the only ones that may.
//!
//! The list knows each page's last visit only, so after a removal, an Undo or a failed load it is
//! read again from the database: until that answer it holds none of what was removed.
//!
//! A page older than the list that is visited again counts from one there, until the list is read
//! again.
//!
//! - `page.id` is never given to another page, even after a removal: other tables may point to it.
//! - `visit.jar` is the login jar of the Space the page was visited in ([`lointain_core::JarId`]:
//!   Space ids change at every start), or NULL for a visit imported from another browser.
//! - `page.visits` counts more than the `visit` rows for an imported page: the other browser's
//!   count comes along, its visits but the last do not. A bookmark has a page and no visit.
//! - `pick` holds what was typed in the bar when a page was picked there, for the ranking
//!   (`lointain_core::picks`): only its beginning, with the page it leads to. A pick goes with
//!   its page, with a cleared range it was made in, with an expiry, and once it has faded.
//!   [`State::picks`] is the newest [`PICKS_CAP`] of them, read whenever the list is.
//! - Private browsing never gets here: its tabs have no jar ([`lointain_core::Browser::tab_jar`]).
//!
//! [`State::recents`] is what the start screen offers: the pages last visited in the Space on
//! screen, by its jar. It is read only while that screen shows ([`poll`]), and again when the
//! history changed. A visit with no jar was made in no Space, so an imported page shows there once
//! it is opened in one.
//!
//! Visits past `[history] keep_days` go here too (`Change::Expire`); `history_expiry.rs` says when.
//!
//! Tests and headless scenes have the same database in memory, which answers at once and writes
//! no file ([`HistoryStore::in_memory`]).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::ErrorKind;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Duration;

use lointain_core::commands::HistoryEntry;
use lointain_core::history::{EPOCH_TIMESTAMP_MIN, HistoryQuery, HistoryRow, LocalDate, Timeline, TimelineBuilder, display_title, host_label};
use lointain_core::picks::{self, Pick};
use lointain_core::session::{self, Gone, HISTORY_CAP, page_key};
use lointain_core::{JarId, TabId, url};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Transaction, params};

use crate::state::State;

pub const FILE: &str = "history.db";

/// The tables' format (`PRAGMA user_version`). A file with a higher one is left alone.
const FORMAT: i64 = 2;
/// Format 1: pages and visits.
const TABLES: &str = "
    CREATE TABLE page (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        key TEXT NOT NULL UNIQUE,
        url TEXT NOT NULL,
        title TEXT NOT NULL,
        visits INTEGER NOT NULL,
        last INTEGER NOT NULL
    );
    CREATE INDEX page_last ON page (last);
    CREATE TABLE visit (
        id INTEGER PRIMARY KEY,
        page INTEGER NOT NULL REFERENCES page (id) ON DELETE CASCADE,
        at INTEGER NOT NULL,
        jar INTEGER
    );
    CREATE INDEX visit_page ON visit (page, at);
    CREATE INDEX visit_at ON visit (at);
    PRAGMA user_version = 1;";
/// What format 2 adds: picks.
const TABLES_2: &str = "
    CREATE TABLE pick (
        id INTEGER PRIMARY KEY,
        page INTEGER NOT NULL REFERENCES page (id) ON DELETE CASCADE,
        typed TEXT NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE INDEX pick_page ON pick (page);
    PRAGMA user_version = 2;";

/// How many picks the browser holds in memory: the newest.
const PICKS_CAP: usize = 5000;

/// How many pages the start screen offers.
pub const RECENTS: usize = 6;

/// How long a write waits for another program that has the file locked (a backup, a database tool).
const LOCKED: Duration = Duration::from_secs(5);

// ---- What the UI holds --------------------------------------------------------------------------

pub struct HistoryStore {
    link: Link,
    /// The list as the database has it, on its way ([`State::refill_history`]).
    refill: Option<Answer<Lists>>,
    recents: Recents,
    /// Goes up with every change, and is no other store's: what was read before is out of date.
    revision: u64,
    /// The visit each loading tab made, to drop if the load fails.
    loading: HashMap<TabId, Loading>,
    /// Tabs whose load failed: their visit counts once the page does load.
    owed: HashSet<TabId>,
}

/// The newest pages, and the newest picks, oldest first.
type Lists = (Vec<HistoryEntry>, Vec<Pick>);

/// The start screen's pages.
#[derive(Default)]
struct Recents {
    /// Whose they are, and the pages, newest first.
    shown: Option<(JarId, Vec<Recent>)>,
    /// What was asked last, and at which revision: not asked again, even when it failed.
    asked: Option<(JarId, u64)>,
    answer: Option<Answer<Vec<Recent>>>,
}

/// A page visited in a Space, for its start screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    pub url: String,
    pub title: String,
}

struct Loading {
    url: String,
    at: u64,
    jar: JarId,
    /// Chromium said the page is there. Until then the visit is of the address the tab was opened
    /// on, which may redirect.
    landed: bool,
}

enum Link {
    Thread { tx: mpsc::Sender<Msg>, problems: mpsc::Receiver<String> },
    Here(Box<RefCell<Db>>),
    Closed,
}

enum Msg {
    Do(Change),
    Ask(Box<dyn FnOnce(&Db) + Send>),
    Close(mpsc::Sender<()>),
}

enum Change {
    Visit { url: String, title: String, at: u64, jar: JarId },
    Retitle { url: String, title: String },
    /// A visit whose load failed.
    Forget { url: String, at: u64, jar: JarId },
    Import(Vec<HistoryEntry>),
    /// A page of the history was picked in the bar.
    Pick(Pick),
    Remove { gone: Gone, into: Removed },
    PutBack(Removed),
    /// Visits more than `days` old at `now` go for good.
    Expire { now: u64, days: u32, told: mpsc::Sender<Expired> },
}

/// What an expiry did: the visits and picks from before `cutoff`, `days` ago, are gone: this many.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expired {
    pub cutoff: u64,
    pub days: u32,
    pub visits: usize,
    pub picks: usize,
}

impl Expired {
    /// Whether anything did.
    pub fn went(&self) -> bool {
        self.visits + self.picks > 0
    }
}

/// What a removal took out of the database, for its Undo: held by the Undo, so it goes with it.
#[derive(Clone, Debug, Default)]
pub struct Removed(Arc<Mutex<Vec<RemovedPage>>>);

impl PartialEq for Removed {
    fn eq(&self, other: &Removed) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Removed {}

/// A page that went, or that lost some of its visits.
#[derive(Debug)]
struct RemovedPage {
    id: i64,
    url: String,
    title: String,
    /// How much its count went down.
    visits: i64,
    /// Its last visit, before.
    last: i64,
    /// The visits that went: when, and in which jar.
    each: Vec<(i64, Option<i64>)>,
    /// The picks that went: what was typed, and when.
    picks: Vec<(String, i64)>,
}

/// An answer on its way ([`HistoryStore::ask`]). Dropping it calls the question off.
pub struct Answer<T> {
    rx: mpsc::Receiver<T>,
    _wanted: Arc<()>,
}

/// Takes the answer if it is there, leaving `slot` empty; empty too when the question failed.
pub fn take<T>(slot: &mut Option<Answer<T>>) -> Option<T> {
    match slot.as_ref()?.rx.try_recv() {
        Ok(v) => {
            *slot = None;
            Some(v)
        }
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => {
            *slot = None;
            None
        }
    }
}

/// Whether anyone still waits for an answer: a long read looks now and then, and stops.
pub struct Wanted(Weak<()>);

impl Wanted {
    fn yes(&self) -> bool {
        self.0.strong_count() > 0
    }
}

fn next_revision() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

/// What a clear would take: pages with a visit in the range, and how many of those stay, visited
/// before it too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reach {
    pub pages: usize,
    pub stay: usize,
}

impl HistoryStore {
    /// Opens `history.db` in `dir`, on its own thread.
    pub fn open(dir: &Path) -> HistoryStore {
        let path = dir.join(FILE);
        let (tx, rx) = mpsc::channel();
        let (problem_tx, problems) = mpsc::channel();
        std::thread::Builder::new().name("lointain-history".into()).spawn(move || run(&path, &rx, &problem_tx)).expect("history thread");
        HistoryStore::over(Link::Thread { tx, problems })
    }

    /// A database in memory holding `pages`, for tests and headless scenes.
    pub fn in_memory(pages: &[HistoryEntry]) -> HistoryStore {
        let mut db = Db::in_memory();
        db.apply(&Change::Import(pages.to_vec())).expect("a database in memory takes pages");
        HistoryStore::over(Link::Here(Box::new(RefCell::new(db))))
    }

    fn over(link: Link) -> HistoryStore {
        HistoryStore { link, refill: None, recents: Recents::default(), revision: next_revision(), loading: HashMap::new(), owed: HashSet::new() }
    }

    /// Adds pages with their last visit, behind the browser's back: for tests.
    pub fn add(&mut self, pages: Vec<HistoryEntry>) {
        self.send(Change::Import(pages));
    }

    /// Adds one visit made in the Space of `jar`, behind the browser's back: for tests and scenes.
    pub fn add_visit(&mut self, url: &str, title: &str, at: u64, jar: JarId) {
        self.send(Change::Visit { url: url.into(), title: title.into(), at, jar });
    }

    /// Changes with every change to the history.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn send(&mut self, change: Change) {
        self.revision = next_revision();
        match &self.link {
            Link::Thread { tx, .. } => drop(tx.send(Msg::Do(change))),
            Link::Here(db) => {
                if let Err(e) = db.borrow_mut().apply(&change) {
                    eprintln!("lointain: history: {e}");
                }
            }
            Link::Closed => {}
        }
    }

    /// Asks the database, once everything sent before is written; the UI is woken for the answer.
    /// A question whose [`Answer`] was dropped before its turn is not read for.
    fn ask<T: Send + 'static>(&self, read: impl FnOnce(&Db, &Wanted) -> rusqlite::Result<Option<T>> + Send + 'static) -> Answer<T> {
        let (tx, rx) = mpsc::channel();
        let alive = Arc::new(());
        let wanted = Wanted(Arc::downgrade(&alive));
        let job = move |db: &Db| {
            if !wanted.yes() {
                return;
            }
            match read(db, &wanted) {
                Ok(Some(v)) => drop(tx.send(v)),
                Ok(None) => {}
                Err(e) => eprintln!("lointain: history: {e}"),
            }
            // Woken when it failed too: what waits for it goes on.
            drop(tx);
            crate::hover_preview::wake_ui();
        };
        match &self.link {
            Link::Thread { tx: thread, .. } => drop(thread.send(Msg::Ask(Box::new(job)))),
            Link::Here(db) => job(&db.borrow()),
            Link::Closed => {}
        }
        Answer { rx, _wanted: alive }
    }

    /// For a test that works while it holds the file locked: writes wait `limit` for it, not
    /// [`LOCKED`], however slow the work.
    pub fn wait_for_lock(&self, limit: Duration) {
        self.ask(move |db, _| db.conn.busy_timeout(limit).map(Some)).rx.recv().expect("the history thread takes the limit");
    }

    /// The newest pages, once everything sent before is written. Waits: for the start, and tests.
    pub fn pages(&self) -> Vec<HistoryEntry> {
        self.lists().0
    }

    fn lists(&self) -> Lists {
        self.ask_lists().rx.recv().unwrap_or_default()
    }

    fn ask_lists(&self) -> Answer<Lists> {
        self.ask(|db, _| Ok(Some((db.pages(HISTORY_CAP)?, db.picks(PICKS_CAP)?))))
    }

    /// The pages last visited in the Space of `jar`.
    fn ask_recents(&self, jar: JarId) -> Answer<Vec<Recent>> {
        self.ask(move |db, wanted| db.recents(jar, wanted))
    }

    /// The History tab's list for `query`, with its first `first` rows read.
    pub fn timeline(&self, query: HistoryQuery, today: LocalDate, clock: Option<(u64, i64)>, first: usize) -> Answer<(Timeline, Vec<HistoryRow>)> {
        self.ask(move |db, wanted| {
            let Some(t) = db.timeline(&query, today, clock, wanted)? else { return Ok(None) };
            let rows = db.rows(&t.rows[..first.min(t.rows.len())], clock)?;
            Ok(Some((t, rows)))
        })
    }

    /// What more rows of a [`Timeline`] say.
    pub fn rows(&self, which: Vec<(i64, u64)>, clock: Option<(u64, i64)>) -> Answer<Vec<HistoryRow>> {
        self.ask(move |db, _| db.rows(&which, clock).map(Some))
    }

    /// How far clearing `span` reaches.
    pub fn reach(&self, span: (u64, u64)) -> Answer<Reach> {
        self.ask(move |db, _| db.reach(span).map(Some))
    }

    /// Deletes the damaged databases set aside in `dir`. Answers with what could not be deleted.
    pub fn delete_set_aside(&self, dir: &Path) -> Answer<Vec<String>> {
        let dir = dir.to_path_buf();
        self.ask(move |_, _| Ok(Some(delete_set_aside(&dir))))
    }

    /// Deletes `favicons/<host>.rgba` files in `dir` for hosts no longer present in `history.db`
    /// or `kept_hosts`, and answers with the hosts from `mem_hosts` that are also no longer live.
    pub fn prune_icons(&self, dir: &Path, mut kept_hosts: HashSet<String>, mem_hosts: Vec<String>) -> Answer<Vec<String>> {
        let dir = dir.to_path_buf();
        self.ask(move |db, _| {
            db.hosts_into(&mut kept_hosts)?;
            crate::files::prune_icons(&dir, &kept_hosts);
            let drop_mem = mem_hosts
                .into_iter()
                .filter(|h| !kept_hosts.contains(&h.to_ascii_lowercase()))
                .collect();
            Ok(Some(drop_mem))
        })
    }

    /// Deletes the visits more than `days` old at `now`. No answer when it failed, or when `now`
    /// is not believed (`believes`): nothing went then.
    pub(crate) fn expire(&mut self, now: u64, days: u32) -> Answer<Expired> {
        let (told, rx) = mpsc::channel();
        // Not a change yet: most days nothing is past its time, and what is on screen stays.
        let revision = self.revision;
        self.send(Change::Expire { now, days, told });
        self.revision = revision;
        Answer { rx, _wanted: Arc::new(()) }
    }

    /// Something the person should know: the file could not be read, opened or written.
    pub fn problem(&self) -> Option<String> {
        match &self.link {
            Link::Thread { problems, .. } => problems.try_recv().ok(),
            _ => None,
        }
    }

    /// Writes what is left and closes the file, waiting `limit` at most.
    pub fn close(&mut self, limit: Duration) {
        if let Link::Thread { tx, .. } = std::mem::replace(&mut self.link, Link::Closed) {
            let (done, wait) = mpsc::channel();
            let _ = tx.send(Msg::Close(done));
            if wait.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
                eprintln!("lointain: history: not all written before quitting");
            }
        }
    }
}

// ---- State: the list and the database, changed together -----------------------------------------

impl State {
    /// Takes `store` for the history, and its newest pages for the list.
    pub fn use_history(&mut self, store: HistoryStore) {
        (self.history, self.picks) = store.lists();
        self.history_store = store;
    }

    /// Where the list and the database differ, for tests: nowhere, while the list has room.
    pub fn check_history(&self) -> Vec<String> {
        fn lines(pages: &[HistoryEntry], picks: &[Pick]) -> std::collections::BTreeSet<String> {
            pages.iter().map(|h| format!("{h:?}")).chain(picks.iter().map(|p| format!("{p:?}"))).collect()
        }
        let (pages, picks) = self.history_store.lists();
        lines(&self.history, &self.picks).symmetric_difference(&lines(&pages, &picks)).cloned().collect()
    }

    /// Records a visit in tab `id`, now. Nothing for a private tab.
    pub(crate) fn record_visit(&mut self, id: TabId, url: &str, title: &str) {
        self.record(id, url, title, true);
    }

    /// Records the visit of a tab just opened on `url`, before its page is there: when that turns
    /// out to be another page, [`State::visit_landed`] moves the visit to it.
    pub(crate) fn record_opening(&mut self, id: TabId, url: &str) {
        self.record(id, url, "", false);
    }

    /// Tab `id` took the address `url`: a visit, unless it is the one made when the tab was opened.
    /// An address that only redirected here was not visited.
    pub(crate) fn visit_landed(&mut self, id: TabId, url: &str) {
        let opening = self.history_store.loading.get_mut(&id).filter(|v| !v.landed && session::recordable(url));
        let Some(v) = opening else { return self.record_visit(id, url, "") };
        if session::page_key(&v.url) == session::page_key(url) {
            v.landed = true;
            return;
        }
        if let Some(v) = self.history_store.loading.remove(&id) {
            self.forget_loading(v);
        }
        self.record_visit(id, url, "");
        self.refill_history();
    }

    /// The page tab `id` was opened on is there, at that very address.
    pub(crate) fn visit_arrived(&mut self, id: TabId) {
        if let Some(v) = self.history_store.loading.get_mut(&id) {
            v.landed = true;
        }
    }

    /// Takes a visit back. The list is to be filled again after it.
    fn forget_loading(&mut self, v: Loading) {
        session::forget_visit(&mut self.history, &v.url);
        self.change_history(Change::Forget { url: v.url, at: v.at, jar: v.jar });
    }

    fn record(&mut self, id: TabId, url: &str, title: &str, landed: bool) {
        let Some(jar) = self.b.tab_jar(id) else { return };
        if !session::recordable(url) {
            return;
        }
        let at = session::unix_now_secs();
        session::visit(&mut self.history, url, title, at, HISTORY_CAP);
        self.change_history(Change::Visit { url: url.into(), title: title.into(), at, jar });
        let store = &mut self.history_store;
        store.owed.remove(&id);
        if self.b.tab(id).is_some_and(|t| t.loading) {
            store.loading.insert(id, Loading { url: url.into(), at, jar, landed });
        } else {
            store.loading.remove(&id);
        }
    }

    /// Remembers that the page at `url` was picked in the bar for `query`. Nothing in private
    /// browsing, or for a page that is not in the history.
    pub(crate) fn record_pick(&mut self, query: &str, url: &str) {
        let (typed, page) = (picks::typed(query), session::page_key(url));
        if self.b.in_private() || typed.is_empty() || !self.history.iter().any(|h| session::page_key(&h.url) == page) {
            return;
        }
        let pick = Pick { typed, page: page.into(), at: session::unix_now_secs() };
        picks::add(&mut self.picks, pick.clone());
        if self.picks.len() > PICKS_CAP {
            self.picks.remove(0);
        }
        // The pages and visits stay as they are: the History tab has nothing to read again.
        let revision = self.history_store.revision;
        self.change_history(Change::Pick(pick));
        self.history_store.revision = revision;
    }

    /// The page in tab `id` says its title. Nothing for a private tab, or for Chromium's error
    /// page, whose title is not the page's.
    pub(crate) fn retitle_history(&mut self, id: TabId, url: &str, title: &str) {
        if self.b.tab_jar(id).is_some() && !self.is_failed(id) {
            session::retitle(&mut self.history, url, title);
            self.change_history(Change::Retitle { url: url.into(), title: title.into() });
        }
    }

    /// The load of `url` in tab `id` failed: the visit it made goes. One that made none (a page
    /// loaded again, or never reached) takes nothing with it. A tab's first load may fail at an address
    /// it was redirected to.
    pub(crate) fn visit_failed(&mut self, id: TabId, url: &str) {
        let Some(v) = self.history_store.loading.remove(&id) else { return };
        if v.landed && !url.is_empty() && !crate::recovery::urls_match(&url::strip_pdf_navpanes(url), &v.url) {
            return;
        }
        self.forget_loading(v);
        self.history_store.owed.insert(id);
        self.refill_history();
    }

    /// Tab `id` is on Chromium's page about a failed load, whose address is no visit yet.
    pub(crate) fn visit_owed(&mut self, id: TabId) {
        self.history_store.owed.insert(id);
    }

    /// The load in tab `id` ended: a later one that fails did not make its visit.
    pub(crate) fn visit_loaded(&mut self, id: TabId) {
        self.history_store.loading.remove(&id);
    }

    /// A page is there in tab `id`. After a failure, this is when it was visited.
    pub(crate) fn visit_owed_is_due(&mut self, id: TabId) {
        if self.history_store.owed.remove(&id)
            && let Some((url, title)) = self.b.tab(id).map(|t| (t.url.clone(), t.title.clone()))
        {
            self.record_visit(id, &url, &title);
        }
    }

    pub(crate) fn forget_tab_visits(&mut self, id: TabId) {
        self.history_store.loading.remove(&id);
        self.history_store.owed.remove(&id);
    }

    /// Merges pages brought from another browser.
    pub(crate) fn import_history(&mut self, pages: Vec<HistoryEntry>) {
        self.change_history(Change::Import(pages.clone()));
        session::merge(&mut self.history, pages);
    }

    /// Takes `gone` out, and returns what [`State::put_back_history`] needs to undo it.
    pub(crate) fn take_history(&mut self, gone: Gone) -> Removed {
        session::remove(&mut self.history, &gone);
        let takes = gone.takes();
        self.picks.retain(|p| !takes(&p.page, p.at));
        drop(takes);
        // Gone from the start screen at once too.
        self.history_store.recents = Recents::default();
        let removed = Removed::default();
        self.change_history(Change::Remove { gone, into: removed.clone() });
        self.refill_history();
        removed
    }

    pub(crate) fn put_back_history(&mut self, removed: Removed) {
        self.change_history(Change::PutBack(removed));
        self.refill_history();
    }

    /// Visits went from the database by age: the list and the History tab are read again.
    pub(crate) fn history_expired(&mut self) {
        self.history_store.revision = next_revision();
        self.history_store.recents = Recents::default();
        self.refill_history();
    }

    /// The pages last visited in the Space on screen, newest first, as last read ([`poll`]). None
    /// in private browsing.
    pub fn recents(&self) -> &[Recent] {
        let jar = self.b.space_jar(self.b.active_space);
        self.history_store.recents.shown.as_ref().filter(|(of, _)| Some(*of) == jar).map_or(&[], |(_, pages)| pages)
    }

    /// Reads [`State::recents`] when the start screen shows and they are not known, or the history
    /// changed. True when they changed.
    fn poll_recents(&mut self) -> bool {
        if self.b.current().active.is_some() {
            return false;
        }
        let Some(jar) = self.b.space_jar(self.b.active_space) else { return false };
        let now = Some((jar, self.history_store.revision));
        if self.history_store.recents.asked != now {
            let answer = self.history_store.ask_recents(jar);
            let recents = &mut self.history_store.recents;
            (recents.asked, recents.answer) = (now, Some(answer));
        }
        let recents = &mut self.history_store.recents;
        let Some(pages) = take(&mut recents.answer) else { return false };
        let pages = Some((jar, pages));
        let changed = recents.shown != pages;
        recents.shown = pages;
        changed
    }

    fn change_history(&mut self, change: Change) {
        self.history_store.send(change);
        // The list on its way was read before this.
        if self.history_store.refill.is_some() {
            self.refill_history();
        }
    }

    /// Reads the list from the database again. An earlier answer still on its way is dropped: it
    /// knows nothing of what changed since.
    fn refill_history(&mut self) {
        self.history_store.refill = Some(self.history_store.ask_lists());
        self.take_refill();
    }

    fn take_refill(&mut self) -> bool {
        let Some(lists) = take(&mut self.history_store.refill) else { return false };
        (self.history, self.picks) = lists;
        true
    }
}

/// Takes the database's answers and problems, when there are some. True when the list changed.
pub fn poll(s: &mut State) -> bool {
    let problem = s.history_store.problem();
    let told = problem.is_some();
    if let Some(p) = problem {
        s.warn(p);
    }
    let recents = s.poll_recents();
    s.take_refill() || recents || told
}

// ---- The thread ---------------------------------------------------------------------------------

fn run(path: &Path, rx: &mpsc::Receiver<Msg>, problems: &mpsc::Sender<String>) {
    let tell = |p: String| {
        eprintln!("lointain: {p}");
        let _ = problems.send(p);
    };
    let (mut db, problem) = Db::open_or_replace(path);
    problem.into_iter().for_each(&tell);
    let mut told = false;
    while let Ok(msg) = rx.recv() {
        match msg {
            Msg::Do(change) => {
                let mut done = db.apply(&change);
                if let Err(e) = &done
                    && damaged(e)
                {
                    drop(db);
                    let problem;
                    (db, problem) = Db::replace(path, e);
                    tell(problem);
                    done = db.apply(&change);
                }
                if let Err(e) = done {
                    // Said once a run: a full disk would say it at every page.
                    if !std::mem::replace(&mut told, true) {
                        tell(format!("Your browsing history could not be saved ({e})."));
                    }
                }
            }
            Msg::Ask(job) => job(&db),
            Msg::Close(done) => {
                drop(db);
                let _ = done.send(());
                return;
            }
        }
    }
}

/// Whether `e` says the file itself is no good, rather than out of reach for now.
fn damaged(e: &rusqlite::Error) -> bool {
    matches!(e.sqlite_error_code(), Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase))
}

// ---- The database -------------------------------------------------------------------------------

struct Db {
    conn: Connection,
}

enum OpenError {
    Sql(rusqlite::Error),
    Io(std::io::Error),
    Newer,
}

impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> OpenError {
        OpenError::Sql(e)
    }
}

impl From<std::io::Error> for OpenError {
    fn from(e: std::io::Error) -> OpenError {
        OpenError::Io(e)
    }
}

/// A Unix time, or a count, as SQLite's signed integers hold it.
fn int(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn count(n: i64) -> u32 {
    u32::try_from(n).unwrap_or(if n < 0 { 0 } else { u32::MAX })
}

fn time(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

/// The span of clearing all history, which takes pages with no visit too.
const EVERYTHING: (u64, u64) = (0, u64::MAX);

impl Db {
    fn in_memory() -> Db {
        Connection::open_in_memory().map_err(OpenError::from).and_then(Db::with).ok().expect("SQLite opens a database in memory")
    }

    /// Opens the file. One that cannot be read is replaced; one that cannot be opened at all is
    /// left alone, with history in memory for this run. Either is said.
    fn open_or_replace(path: &Path) -> (Db, Option<String>) {
        let (db, problem) = match Db::open(path) {
            Ok(db) => return (db, None),
            // The plain error code: its tables are not ours, or not there.
            Err(OpenError::Sql(e)) if damaged(&e) || e.sqlite_error_code() == Some(ErrorCode::Unknown) => Db::replace(path, &e),
            Err(OpenError::Sql(e)) => Db::for_this_run(&e.to_string()),
            Err(OpenError::Io(e)) => Db::for_this_run(&e.to_string()),
            Err(OpenError::Newer) => Db::for_this_run("a newer Lointain wrote it"),
        };
        (db, Some(problem))
    }

    /// Sets the file aside, which `e` says cannot be read, and starts a new one.
    fn replace(path: &Path, e: &rusqlite::Error) -> (Db, String) {
        match set_aside(path).map(|kept| (kept, Db::open(path))) {
            Ok((kept, Ok(db))) => (db, format!("Your browsing history could not be read ({e}). It is kept as {kept}, and a new one starts.")),
            _ => Db::for_this_run(&e.to_string()),
        }
    }

    fn for_this_run(why: &str) -> (Db, String) {
        (Db::in_memory(), format!("Your browsing history could not be opened ({why}). Pages you visit now are forgotten when you quit."))
    }

    fn open(path: &Path) -> Result<Db, OpenError> {
        // Only its owner may read it; SQLite gives its log the same permissions.
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path) {
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?,
            Err(e) => return Err(e.into()),
        }
        let db = Db::with(Connection::open(path)?)?;
        // Reads through the pages the browser starts from, so damage there shows now.
        db.pages(HISTORY_CAP)?;
        db.picks(PICKS_CAP)?;
        Ok(db)
    }

    fn with(mut conn: Connection) -> Result<Db, OpenError> {
        conn.busy_timeout(LOCKED)?;
        let format: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if format > FORMAT {
            return Err(OpenError::Newer);
        }
        // With a write-ahead log a visit costs no wait for the disk and survives a crash of the
        // app. What is deleted is overwritten, not only unlinked.
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA secure_delete = ON; PRAGMA foreign_keys = ON;")?;
        if format < FORMAT {
            // Whole or not at all, so a kill in the middle leaves the file as it was.
            let tx = conn.transaction()?;
            if format < 1 {
                tx.execute_batch(TABLES)?;
            }
            tx.execute_batch(TABLES_2)?;
            tx.commit()?;
        }
        Ok(Db { conn })
    }

    /// The newest `cap` pages, oldest first.
    fn pages(&self, cap: usize) -> rusqlite::Result<Vec<HistoryEntry>> {
        let mut st = self.conn.prepare_cached("SELECT url, title, visits, last FROM page ORDER BY last DESC, id DESC LIMIT ?1")?;
        let rows = st.query_map([int(cap as u64)], |r| {
            Ok(HistoryEntry {
                url: r.get(0)?,
                title: r.get(1)?,
                visits: count(r.get(2)?),
                last: time(r.get(3)?),
            })
        })?;
        let mut pages = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        pages.reverse();
        Ok(pages)
    }

    /// The newest `cap` picks, oldest first.
    fn picks(&self, cap: usize) -> rusqlite::Result<Vec<Pick>> {
        let mut st = self.conn.prepare_cached("SELECT k.typed, p.key, k.at FROM pick k JOIN page p ON p.id = k.page ORDER BY k.at DESC, k.id DESC LIMIT ?1")?;
        let rows = st.query_map([int(cap as u64)], |r| Ok(Pick { typed: r.get(0)?, page: r.get(1)?, at: time(r.get(2)?) }))?;
        let mut picks = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        picks.reverse();
        Ok(picks)
    }

    /// The pages last visited in `jar`, newest first. Only those that loaded (they have a title): a
    /// failed address is no place to go back to. `None` when nobody waits for them any more.
    fn recents(&self, jar: JarId, wanted: &Wanted) -> rusqlite::Result<Option<Vec<Recent>>> {
        const LOOK_UP_EVERY: usize = 1024;
        // From the newest visit back, so it stops at once in a Space that is used.
        let mut st = self.conn.prepare_cached("SELECT page, jar IS ?1 FROM visit INDEXED BY visit_at ORDER BY at DESC, id DESC")?;
        let mut page = self.conn.prepare_cached("SELECT url, title FROM page WHERE id = ?1 AND title <> ''")?;
        let (mut seen, mut out) = (HashSet::new(), vec![]);
        let mut rows = st.query([int(jar.0)])?;
        let mut n = 0;
        while let Some(r) = rows.next()? {
            n += 1;
            if n % LOOK_UP_EVERY == 0 && !wanted.yes() {
                return Ok(None);
            }
            let id: i64 = r.get(0)?;
            if !r.get(1)? || !seen.insert(id) {
                continue;
            }
            out.extend(page.query_row([id], |r| Ok(Recent { url: r.get(0)?, title: r.get(1)? })).optional()?);
            if out.len() == RECENTS {
                break;
            }
        }
        Ok(Some(out))
    }

    /// Inserts the lowercased host of every page currently in the database into `out`.
    fn hosts_into(&self, out: &mut HashSet<String>) -> rusqlite::Result<()> {
        let mut st = self.conn.prepare_cached("SELECT url FROM page")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            if let Some(host) = url::host_str(r.get_ref(0)?.as_str()?) {
                out.insert(host.to_ascii_lowercase());
            }
        }
        Ok(())
    }

    /// The rows that answer `query`. `None` when nobody waits for them any more.
    fn timeline(&self, query: &HistoryQuery, today: LocalDate, clock: Option<(u64, i64)>, wanted: &Wanted) -> rusqlite::Result<Option<Timeline>> {
        const LOOK_UP_EVERY: usize = 1024;
        let resolve = |ts| crate::history::resolve_timestamp(ts, clock);
        let mut b = TimelineBuilder::new(query, today, resolve);
        let mut st = self.conn.prepare_cached("SELECT id, url, title, visits, last FROM page")?;
        let mut rows = st.query([])?;
        let mut n = 0;
        while let Some(r) = rows.next()? {
            let (visits, last): (i64, i64) = (r.get(3)?, r.get(4)?);
            b.page(r.get(0)?, r.get_ref(1)?.as_str()?, r.get_ref(2)?.as_str()?, count(visits), time(last));
            n += 1;
            if n % LOOK_UP_EVERY == 0 && !wanted.yes() {
                return Ok(None);
            }
        }
        // From the index on (page, at) alone, in its order.
        let (from, to) = query.span(today, resolve).unwrap_or((0, u64::MAX));
        let mut st = self.conn.prepare_cached("SELECT page, at FROM visit INDEXED BY visit_page WHERE at >= ?1 AND at < ?2 ORDER BY page, at")?;
        let mut rows = st.query([int(from), int(to)])?;
        while let Some(r) = rows.next()? {
            b.visit(r.get(0)?, time(r.get(1)?));
            n += 1;
            if n % LOOK_UP_EVERY == 0 && !wanted.yes() {
                return Ok(None);
            }
        }
        Ok(Some(b.finish()))
    }

    /// What the rows for these pages and visits say. A page gone since has none.
    fn rows(&self, which: &[(i64, u64)], clock: Option<(u64, i64)>) -> rusqlite::Result<Vec<HistoryRow>> {
        let mut st = self.conn.prepare_cached("SELECT url, title, (SELECT jar FROM visit WHERE page = ?1 AND at = ?2 ORDER BY id DESC LIMIT 1) FROM page WHERE id = ?1")?;
        let mut out = Vec::with_capacity(which.len());
        for &(page, at) in which {
            let row = st.query_row([page, int(at)], |r| {
                let (url, title, jar): (String, String, Option<i64>) = (r.get(0)?, r.get(1)?, r.get(2)?);
                let (title, host) = (display_title(&title, &url), host_label(&url));
                Ok(HistoryRow { page, url, title, host, at, stamp: crate::history::resolve_timestamp(at, clock), jar: jar.map(|j| JarId(time(j))) })
            });
            out.extend(row.optional()?);
        }
        Ok(out)
    }

    fn reach(&self, (from, to): (u64, u64)) -> rusqlite::Result<Reach> {
        let size = |n: i64| usize::try_from(n).unwrap_or(0);
        if (from, to) == EVERYTHING {
            return self.conn.query_row("SELECT count(*) FROM page", [], |r| Ok(Reach { pages: size(r.get(0)?), stay: 0 }));
        }
        self.conn.query_row(
            "SELECT count(*), coalesce(sum(EXISTS (SELECT 1 FROM visit WHERE page = p.page AND at < ?1)), 0)
             FROM (SELECT DISTINCT page FROM visit WHERE at >= ?1 AND at < ?2) p",
            [int(from), int(to)],
            |r| Ok(Reach { pages: size(r.get(0)?), stay: size(r.get(1)?) }),
        )
    }

    /// Makes one change, whole or not at all.
    fn apply(&mut self, change: &Change) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        let mut taken = None;
        let mut expired = None;
        let mut faded = 0;
        match change {
            Change::Visit { url, title, at, jar } => {
                let page: i64 = tx
                    .prepare_cached(
                        "INSERT INTO page (key, url, title, visits, last) VALUES (?1, ?2, ?3, 1, ?4)
                         ON CONFLICT (key) DO UPDATE SET visits = visits + 1, last = excluded.last, title = iif(excluded.title = '', title, excluded.title)
                         RETURNING id",
                    )?
                    .query_row(params![page_key(url), url, title, int(*at)], |r| r.get(0))?;
                add_visit(&tx, page, int(*at), Some(int(jar.0)))?;
            }
            Change::Retitle { url, title } => {
                tx.prepare_cached("UPDATE page SET title = ?2 WHERE key = ?1")?.execute([page_key(url), title])?;
            }
            Change::Forget { url, at, jar } => forget(&tx, page_key(url), int(*at), int(jar.0))?,
            Change::Import(pages) => pages.iter().try_for_each(|p| import(&tx, p))?,
            Change::Pick(p) => faded = pick(&tx, p)?,
            Change::Remove { gone, into } => taken = Some((remove(&tx, gone)?, into)),
            Change::PutBack(removed) => {
                let pages = removed.0.lock().unwrap();
                pages.iter().try_for_each(|p| put_back(&tx, p))?;
            }
            Change::Expire { now, days, told } if believes(&tx, *now)? => {
                let cutoff = now.saturating_sub(u64::from(*days) * DAY);
                let (visits, picks) = expire(&tx, int(cutoff))?;
                expired = Some((Expired { cutoff, days: *days, visits, picks }, told));
            }
            Change::Expire { .. } => eprintln!("lointain: the date is far past the last visit: old history is kept until it has stood a day"),
        }
        tx.commit()?;
        if let Some((pages, into)) = taken {
            *into.0.lock().unwrap() = pages;
            self.empty_log()?;
        }
        if let Some((done, told)) = expired {
            if done.went() {
                self.empty_log()?;
            }
            let _ = told.send(done);
            crate::hover_preview::wake_ui();
        }
        if faded > 0 {
            self.empty_log()?;
        }
        Ok(())
    }

    /// The log still holds deleted pages as they were.
    fn empty_log(&self) -> rusqlite::Result<()> {
        self.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
    }
}

// ---- One change: expiry, visits, picks, removal & Undo ------------------------------------------

const DAY: u64 = 86_400;
/// A date this far past the last visit is a long absence or a wrong clock.
const LONG: u64 = 180 * DAY;

/// Whether the date is one to delete by. A clock set ahead would make all history old: one more
/// than [`LONG`] past the newest visit waits until a visit made under it is a day old.
fn believes(tx: &Transaction, now: u64) -> rusqlite::Result<bool> {
    let seen: Option<i64> = tx.prepare_cached("SELECT max(at) FROM visit WHERE at <= ?1")?.query_row([int(now.saturating_sub(DAY))], |r| r.get(0))?;
    Ok(seen.is_none_or(|at| now.saturating_sub(time(at)) <= LONG))
}

/// Deletes the picks and visits before `cutoff`, and the pages that leaves with no visit; returns
/// how many visits, and picks. A count above a page's own visits goes with the imported visit it came with, as those
/// it counts were older still. A bookmark that was visited goes back to having no date.
fn expire(tx: &Transaction, cutoff: i64) -> rusqlite::Result<(usize, usize)> {
    let count = || tx.prepare_cached("SELECT count(*) FROM pick")?.query_row([], |r| r.get::<_, i64>(0));
    let picks = count()?;
    tx.prepare_cached("DELETE FROM pick WHERE at < ?1")?.execute([cutoff])?;
    let pages: Vec<i64> = tx.prepare_cached("SELECT DISTINCT page FROM visit WHERE at < ?1")?.query_map([cutoff], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut read = tx.prepare_cached(
        "SELECT p.visits, count(*), sum(v.at < ?2), max(v.at), coalesce(max(v.at < ?2 AND v.jar IS NULL), 0), coalesce(max(v.at >= ?2 AND v.jar IS NULL), 0)
         FROM page p JOIN visit v ON v.page = p.id WHERE p.id = ?1",
    )?;
    let mut drop_visits = tx.prepare_cached("DELETE FROM visit WHERE page = ?1 AND at < ?2")?;
    let mut drop_page = tx.prepare_cached("DELETE FROM page WHERE id = ?1")?;
    let mut keep = tx.prepare_cached("UPDATE page SET visits = ?2, last = ?3 WHERE id = ?1")?;
    let mut gone = 0;
    for page in pages {
        let (visits, rows, old, last, import_gone, import_left): (i64, i64, i64, i64, bool, bool) =
            read.query_row([page, cutoff], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?;
        let uncounted = if import_gone && !import_left { 0 } else { (visits - rows).max(0) };
        gone += old as usize;
        match rows - old {
            // A bookmark counts for one, and has no imported visit.
            0 if uncounted == 1 => {
                drop_visits.execute([page, cutoff])?;
                keep.execute([page, 1, NO_DATE])?;
            }
            0 => drop(drop_page.execute([page])?),
            left => {
                drop_visits.execute([page, cutoff])?;
                keep.execute([page, left + uncounted, last])?;
            }
        }
    }
    Ok((gone, (picks - count()?) as usize))
}

fn add_visit(tx: &Transaction, page: i64, at: i64, jar: Option<i64>) -> rusqlite::Result<()> {
    tx.prepare_cached("INSERT INTO visit (page, at, jar) VALUES (?1, ?2, ?3)")?.execute(params![page, at, jar])?;
    Ok(())
}

/// Adds a pick, if its page is still there, and drops what adds nothing: the older ones of the
/// same page for the same text, and those that have faded. Returns how many had faded.
fn pick(tx: &Transaction, p: &Pick) -> rusqlite::Result<usize> {
    let page: Option<i64> = tx.prepare_cached("SELECT id FROM page WHERE key = ?1")?.query_row([&p.page], |r| r.get(0)).optional()?;
    let Some(page) = page else { return Ok(0) };
    add_pick(tx, page, &p.typed, int(p.at))?;
    tx.prepare_cached("DELETE FROM pick WHERE id IN (SELECT id FROM pick WHERE page = ?1 AND typed = ?2 ORDER BY at DESC, id DESC LIMIT -1 OFFSET ?3)")?
        .execute(params![page, p.typed, picks::SAME_MAX as i64])?;
    if !believes(tx, p.at)? {
        return Ok(0);
    }
    tx.prepare_cached("DELETE FROM pick WHERE at < ?1")?.execute([int(p.at.saturating_sub(picks::KEPT_SECS))])
}

fn add_pick(tx: &Transaction, page: i64, typed: &str, at: i64) -> rusqlite::Result<()> {
    tx.prepare_cached("INSERT INTO pick (page, typed, at) VALUES (?1, ?2, ?3)")?.execute(params![page, typed, at])?;
    Ok(())
}

/// As [`session::merge`]. Importing the same page twice adds no second visit.
fn import(tx: &Transaction, p: &HistoryEntry) -> rusqlite::Result<()> {
    let page: i64 = tx
        .prepare_cached(
            "INSERT INTO page (key, url, title, visits, last) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (key) DO UPDATE SET visits = max(visits, excluded.visits), last = max(last, excluded.last), title = iif(title = '', excluded.title, title)
             RETURNING id",
        )?
        .query_row(params![page_key(&p.url), p.url, p.title, p.visits, int(p.last)], |r| r.get(0))?;
    if p.last >= EPOCH_TIMESTAMP_MIN {
        tx.prepare_cached("INSERT INTO visit (page, at) SELECT ?1, ?2 WHERE NOT EXISTS (SELECT 1 FROM visit WHERE page = ?1 AND at = ?2)")?
            .execute([page, int(p.last)])?;
    }
    Ok(())
}

/// Takes out one visit, and its page when that leaves it none. A bookmark that was never loaded
/// goes back to having no date.
fn forget(tx: &Transaction, key: &str, at: i64, jar: i64) -> rusqlite::Result<()> {
    let page: Option<i64> = tx
        .prepare_cached(
            "DELETE FROM visit WHERE id = (SELECT v.id FROM visit v JOIN page p ON p.id = v.page WHERE p.key = ?1 AND v.at = ?2 AND v.jar = ?3 ORDER BY v.id DESC LIMIT 1)
             RETURNING page",
        )?
        .query_row(params![key, at, jar], |r| r.get(0))
        .optional()?;
    let Some(page) = page else { return Ok(()) };
    let left = lose_visits(tx, page, 1)?;
    if left == 0 {
        tx.prepare_cached("DELETE FROM page WHERE id = ?1")?.execute([page])?;
    }
    Ok(())
}

/// Counts `page` again after `lost` of its visits were deleted, and returns its count.
fn lose_visits(tx: &Transaction, page: i64, lost: i64) -> rusqlite::Result<i64> {
    let (rows, last): (i64, Option<i64>) = tx.prepare_cached("SELECT count(*), max(at) FROM visit WHERE page = ?1")?.query_row([page], |r| Ok((r.get(0)?, r.get(1)?)))?;
    // Never below the visits there are: an import counts the larger number, not the sum.
    tx.prepare_cached("UPDATE page SET visits = max(visits - ?2, ?3), last = ?4 WHERE id = ?1 RETURNING visits")?
        .query_row(params![page, lost, rows, last.unwrap_or(NO_DATE)], |r| r.get(0))
}

/// [`HistoryEntry::last`] of a page with no visit to date, as an import gives a bookmark.
const NO_DATE: i64 = 1;

/// Takes out the pages named with all their visits and picks, and the visits and picks in the
/// range, or of one page in a span of its own. A page the range leaves with no visit goes, whatever another browser's count said; one
/// that only had picks in it (its open tab was picked) stays.
fn remove(tx: &Transaction, gone: &Gone) -> rusqlite::Result<Vec<RemovedPage>> {
    let mut whole: Vec<i64> = vec![];
    // The spans each other page loses.
    let mut in_part: BTreeMap<i64, Vec<[i64; 2]>> = BTreeMap::new();
    let mut by_key = tx.prepare_cached("SELECT id FROM page WHERE key = ?1")?;
    for url in &gone.urls {
        whole.extend(by_key.query_row([page_key(url)], |r| r.get::<_, i64>(0)).optional()?);
    }
    let ids = |sql: &str, of: &[i64]| -> rusqlite::Result<Vec<i64>> { tx.prepare_cached(sql)?.query_map(rusqlite::params_from_iter(of), |r| r.get(0))?.collect() };
    match gone.range {
        Some(EVERYTHING) => whole = ids("SELECT id FROM page", &[])?,
        Some((from, to)) => {
            let span = [int(from), int(to)];
            for id in ids("SELECT page FROM visit WHERE at >= ?1 AND at < ?2 UNION SELECT page FROM pick WHERE at >= ?1 AND at < ?2", &span)? {
                in_part.entry(id).or_default().push(span);
            }
        }
        None => {}
    }
    for (url, (from, to)) in &gone.visits {
        if let Some(id) = by_key.query_row([page_key(url)], |r| r.get::<_, i64>(0)).optional()? {
            in_part.entry(id).or_default().push([int(*from), int(*to)]);
        }
    }
    let mut times = tx.prepare_cached("SELECT at FROM visit WHERE page = ?1")?;
    for (id, spans) in &in_part {
        let (mut goes, mut stays) = (false, false);
        for at in times.query_map([id], |r| r.get::<_, i64>(0))? {
            let at = at?;
            if spans.iter().any(|s| s[0] <= at && at < s[1]) { goes = true } else { stays = true }
        }
        if goes && !stays {
            whole.push(*id);
        }
    }
    whole.sort_unstable();
    whole.dedup();
    let mut out = vec![];
    let mut page = tx.prepare_cached("SELECT url, title, visits, last FROM page WHERE id = ?1")?;
    let mut each = tx.prepare_cached("SELECT at, jar FROM visit WHERE page = ?1 AND at >= ?2 AND at < ?3 ORDER BY id")?;
    let mut typed = tx.prepare_cached("SELECT typed, at FROM pick WHERE page = ?1 AND at >= ?2 AND at < ?3 ORDER BY id")?;
    let mut read = |id: i64, from: i64, to: i64| -> rusqlite::Result<RemovedPage> {
        let each = each.query_map([id, from, to], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let picks = typed.query_map([id, from, to], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        page.query_row([id], |r| Ok(RemovedPage { id, url: r.get(0)?, title: r.get(1)?, visits: r.get(2)?, last: r.get(3)?, each, picks }))
    };
    let mut drop_picks = tx.prepare_cached("DELETE FROM pick WHERE page = ?1 AND at >= ?2 AND at < ?3")?;
    for (id, spans) in in_part.into_iter().filter(|(id, _)| whole.binary_search(id).is_err()) {
        let mut lost: Option<RemovedPage> = None;
        // Each is gone before the next is read: what two spans share is taken once.
        for [from, to] in spans {
            let p = read(id, from, to)?;
            tx.prepare_cached("DELETE FROM visit WHERE page = ?1 AND at >= ?2 AND at < ?3")?.execute([id, from, to])?;
            drop_picks.execute([id, from, to])?;
            match &mut lost {
                Some(l) => {
                    l.each.extend(p.each);
                    l.picks.extend(p.picks);
                }
                None => lost = Some(p),
            }
        }
        let Some(mut p) = lost.filter(|p| !p.each.is_empty() || !p.picks.is_empty()) else { continue };
        // One that only had picks there (its open tab was picked) keeps its count.
        p.visits = if p.each.is_empty() { 0 } else { p.visits - lose_visits(tx, id, p.each.len() as i64)? };
        out.push(p);
    }
    for id in whole {
        out.push(read(id, i64::MIN, i64::MAX)?);
        tx.prepare_cached("DELETE FROM page WHERE id = ?1")?.execute([id])?;
    }
    Ok(out)
}

/// Undoes [`remove`]: the page under its old id, or its visits added to the page as it is now.
fn put_back(tx: &Transaction, p: &RemovedPage) -> rusqlite::Result<()> {
    // Only picks went: they come back if the page is still there.
    if p.visits == 0 && p.each.is_empty() {
        let page: Option<i64> = tx.prepare_cached("SELECT id FROM page WHERE key = ?1")?.query_row([page_key(&p.url)], |r| r.get(0)).optional()?;
        return page.map_or(Ok(()), |page| p.picks.iter().try_for_each(|(typed, at)| add_pick(tx, page, typed, *at)));
    }
    let page: i64 = tx
        .prepare_cached(
            "INSERT INTO page (id, key, url, title, visits, last) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (key) DO UPDATE SET visits = visits + excluded.visits, last = max(last, excluded.last), title = iif(title = '', excluded.title, title)
             RETURNING id",
        )?
        .query_row(params![p.id, page_key(&p.url), p.url, p.title, p.visits, p.last], |r| r.get(0))?;
    p.each.iter().try_for_each(|&(at, jar)| add_visit(tx, page, at, jar))?;
    p.picks.iter().try_for_each(|(typed, at)| add_pick(tx, page, typed, *at))
}

/// The name of a damaged database set aside, up to when.
const SET_ASIDE: &str = "history.broken-";

fn delete_set_aside(dir: &Path) -> Vec<String> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path());
    let ours = files.filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(SET_ASIDE)));
    ours.filter(|p| std::fs::remove_file(p).is_err_and(|e| e.kind() != ErrorKind::NotFound)).map(|p| p.display().to_string()).collect()
}

/// Moves a file that cannot be read, and its log, out of the way. Returns its new name.
fn set_aside(path: &Path) -> std::io::Result<String> {
    let name = format!("{SET_ASIDE}{}.db", session::unix_now_secs());
    let aside = path.with_file_name(&name);
    let beside = |p: &Path, suffix: &str| PathBuf::from(format!("{}{suffix}", p.display()));
    std::fs::rename(path, &aside)?;
    for suffix in ["-wal", "-shm"] {
        match std::fs::rename(beside(path, suffix), beside(&aside, suffix)) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use lointain_engine::tab_page;
    use std::collections::BTreeMap;

    use super::*;

    const T: u64 = 1_797_118_000;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lointain-history-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn visit(url: &str, title: &str, at: u64, jar: u64) -> Change {
        Change::Visit { url: url.into(), title: title.into(), at, jar: JarId(jar) }
    }

    fn picked(url: &str, typed: &str, at: u64) -> Pick {
        Pick { typed: typed.into(), page: page_key(url).into(), at }
    }

    /// Every visit: the page's id and address, when, and in which jar.
    fn visits(db: &Db) -> Vec<(i64, String, i64, Option<i64>)> {
        let mut st = db.conn.prepare("SELECT p.id, p.url, v.at, v.jar FROM visit v JOIN page p ON p.id = v.page ORDER BY v.at, p.url, v.jar").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }

    fn entry(url: &str, title: &str, visits: u32, last: u64) -> HistoryEntry {
        HistoryEntry { url: url.into(), title: title.into(), visits, last }
    }

    fn holds(dir: &Path, needle: &str) -> bool {
        std::fs::read_dir(dir).unwrap().flatten().any(|f| std::fs::read(f.path()).unwrap().windows(needle.len()).any(|w| w == needle.as_bytes()))
    }

    #[test]
    fn each_visit_is_kept_with_its_time_and_jar_and_a_page_once() {
        let mut db = Db::in_memory();
        for c in [visit("https://a.example", "", T, 0), visit("https://a.example/", "A", T + 5, 3), visit("https://a.example/x", "", T + 6, 0)] {
            db.apply(&c).unwrap();
        }
        db.apply(&Change::Retitle { url: "https://a.example/x".into(), title: "X".into() }).unwrap();
        db.apply(&visit("https://a.example/x", "", T + 7, 0)).unwrap();
        assert_eq!(db.pages(10).unwrap(), [entry("https://a.example", "A", 2, T + 5), entry("https://a.example/x", "X", 2, T + 7)]);
        assert_eq!(db.pages(1).unwrap().len(), 1, "the newest only");
        let (t, home) = (T as i64, "https://a.example".to_string());
        assert_eq!(visits(&db)[..2], [(1, home.clone(), t, Some(0)), (1, home, t + 5, Some(3))]);
    }

    /// A failed load takes its own visit, and the page only if that was all there was of it.
    #[test]
    fn a_failed_visit_goes_alone() {
        let mut db = Db::in_memory();
        db.apply(&Change::Import(vec![entry("https://bookmark.example", "B", 1, 1)])).unwrap();
        let fail = |url: &str, at, jar| Change::Forget { url: url.into(), at, jar: JarId(jar) };
        for c in [visit("https://a.example", "A", T, 0), visit("https://a.example", "", T + 9, 0), visit("https://a.example", "", T + 9, 1), visit("https://bookmark.example", "", T, 0), visit("https://b.example", "", T, 0)] {
            db.apply(&c).unwrap();
        }
        db.apply(&fail("https://a.example/", T + 9, 1)).unwrap();
        assert_eq!(visits(&db).iter().filter(|v| v.1 == "https://a.example").map(|v| v.3).collect::<Vec<_>>(), [Some(0), Some(0)], "the one of its jar");
        db.apply(&fail("https://a.example/", T + 9, 0)).unwrap();
        db.apply(&fail("https://bookmark.example/", T, 0)).unwrap();
        db.apply(&fail("https://b.example/", T, 0)).unwrap();
        let left = [entry("https://bookmark.example", "B", 1, 1), entry("https://a.example", "A", 1, T)];
        assert_eq!(db.pages(10).unwrap(), left, "a is as it was, the bookmark has no date again, b left no trace");
        db.apply(&fail("https://a.example/", T + 1, 0)).unwrap();
        assert_eq!(db.pages(10).unwrap(), left, "no such visit: nothing goes");
    }

    /// Clearing a range takes its visits; what the dialog counted is what went.
    #[test]
    fn a_range_takes_its_visits_and_leaves_the_others() {
        let mut db = Db::in_memory();
        db.apply(&Change::Import(vec![entry("https://imported.example", "I", 40, T + 5), entry("https://bookmark.example", "B", 1, 1)])).unwrap();
        for c in [visit("https://a.example", "A", T, 0), visit("https://a.example", "", T + 5, 0), visit("https://a.example", "", T + 9, 2), visit("https://b.example", "B", T + 6, 0)] {
            db.apply(&c).unwrap();
        }
        assert_eq!(db.reach((T + 5, T + 10)).unwrap(), Reach { pages: 3, stay: 1 });
        assert_eq!(db.reach(EVERYTHING).unwrap(), Reach { pages: 4, stay: 0 });
        let before = (db.pages(10).unwrap(), visits(&db));
        let into = Removed::default();
        db.apply(&Change::Remove { gone: Gone::span((T + 5, T + 10)), into: into.clone() }).unwrap();
        assert_eq!(db.pages(10).unwrap(), [entry("https://bookmark.example", "B", 1, 1), entry("https://a.example", "A", 1, T)], "another browser's count keeps no page whose visits all went");
        assert_eq!(db.reach((T + 5, T + 10)).unwrap(), Reach { pages: 0, stay: 0 });
        db.apply(&Change::PutBack(into)).unwrap();
        assert_eq!((db.pages(10).unwrap(), visits(&db)), before);
    }

    /// Ids are what other tables will point to: an Undo brings the old one back, and a removed
    /// page's is never given to another.
    #[test]
    fn a_pages_id_is_its_own_for_good() {
        let mut db = Db::in_memory();
        db.apply(&visit("https://a.example", "A", T, 0)).unwrap();
        db.apply(&visit("https://b.example", "B", T, 0)).unwrap();
        let into = Removed::default();
        db.apply(&Change::Remove { gone: Gone::ALL, into: into.clone() }).unwrap();
        db.apply(&visit("https://c.example", "C", T + 1, 0)).unwrap();
        db.apply(&visit("https://b.example", "", T + 2, 0)).unwrap();
        db.apply(&Change::PutBack(into)).unwrap();
        let ids: Vec<_> = visits(&db).into_iter().map(|(id, url, at, _)| (id, url, at as u64 - T)).collect();
        let (a, b, c) = ("https://a.example".to_string(), "https://b.example".to_string(), "https://c.example".to_string());
        assert_eq!(ids, [(1, a, 0), (4, b.clone(), 0), (3, c, 1), (4, b, 2)], "b, visited since, keeps its new id and both visits");
    }

    #[test]
    fn an_import_adds_no_visits_but_the_last_and_none_twice() {
        let mut db = Db::in_memory();
        db.apply(&visit("https://a.example", "A", T, 0)).unwrap();
        let pages = vec![entry("https://a.example/", "Other", 9, T - 50), entry("https://bookmark.example", "B", 1, 1), entry("https://new.example", "N", 4, T + 9)];
        for _ in 0..2 {
            db.apply(&Change::Import(pages.clone())).unwrap();
        }
        assert_eq!(db.pages(10).unwrap(), [entry("https://bookmark.example", "B", 1, 1), entry("https://a.example", "A", 9, T), entry("https://new.example", "N", 4, T + 9)]);
        let got: Vec<_> = visits(&db).into_iter().map(|(_, _, at, jar)| (at as u64, jar)).collect();
        assert_eq!(got, [(T - 50, None), (T, Some(0)), (T + 9, None)]);
    }

    /// What the expiry says it did; `None` when it does not believe the date.
    fn expire_at(db: &mut Db, now: u64, days: u32) -> Option<usize> {
        let (told, rx) = mpsc::channel();
        db.apply(&Change::Expire { now, days, told }).unwrap();
        let done = rx.try_recv().ok()?;
        assert_eq!((done.cutoff, done.days), (now - u64::from(days) * DAY, days));
        Some(done.visits)
    }

    /// Visits go once they are older than the limit, to the second, and pages with their last one.
    /// What an import counted goes with the visit it was dated by; a bookmark never goes.
    #[test]
    fn an_expiry_takes_old_visits_and_pages_left_with_none() {
        let mut db = Db::in_memory();
        let old = T - 30 * DAY;
        db.apply(&Change::Import(vec![entry("https://bookmark.example", "B", 1, 1), entry("https://visited-bookmark.example", "V", 1, 1), entry("https://imported.example", "I", 40, old - 1), entry("https://both.example", "Both", 40, old - 1)])).unwrap();
        for (url, at) in [("https://edge.example", old - 1), ("https://edge.example", old), ("https://edge.example", T), ("https://gone.example", old - 9), ("https://gone.example", old - 1), ("https://visited-bookmark.example", old - 1), ("https://both.example", T - 5)] {
            db.apply(&visit(url, "", at, 0)).unwrap();
        }
        assert_eq!(expire_at(&mut db, T, 30), Some(6));
        let undated = |url, title| entry(url, title, 1, 1);
        assert_eq!(
            db.pages(10).unwrap(),
            [undated("https://bookmark.example", "B"), undated("https://visited-bookmark.example", "V"), entry("https://both.example", "Both", 1, T - 5), entry("https://edge.example", "", 2, T)]
        );
        assert_eq!(visits(&db).len(), 3);
        assert_eq!(expire_at(&mut db, T, 30), Some(0), "nothing more to take");
    }

    /// An Undo of a removal made before an expiry brings back what it took, whole; what is past
    /// its time goes again with the next expiry.
    #[test]
    fn an_undo_after_an_expiry_brings_old_visits_back_until_the_next_one() {
        let mut db = Db::in_memory();
        for at in [T - 40 * DAY, T - 5] {
            db.apply(&visit("https://a.example", "A", at, 0)).unwrap();
        }
        let into = Removed::default();
        db.apply(&Change::Remove { gone: Gone::ALL, into: into.clone() }).unwrap();
        assert_eq!(expire_at(&mut db, T, 30), Some(0));
        db.apply(&Change::PutBack(into)).unwrap();
        assert_eq!(visits(&db).len(), 2);
        assert_eq!(expire_at(&mut db, T + DAY, 30), Some(1));
        assert_eq!(db.pages(10).unwrap(), [entry("https://a.example", "A", 1, T - 5)]);
    }

    /// A clock set years ahead deletes nothing, however often the browser starts and whatever is
    /// visited meanwhile, until it has stood a day. An absence of months is believed.
    #[test]
    fn a_date_far_past_the_last_visit_deletes_nothing_for_a_day() {
        let mut db = Db::in_memory();
        db.apply(&visit("https://a.example", "A", T, 0)).unwrap();
        let ahead = T + 5 * 365 * DAY;
        assert_eq!(expire_at(&mut db, ahead, 30), None);
        db.apply(&visit("https://b.example", "B", ahead + 60, 0)).unwrap();
        assert_eq!(expire_at(&mut db, ahead + 120, 30), None, "a visit under the wrong date does not confirm it");
        assert_eq!(expire_at(&mut db, T + DAY, 30), Some(0), "the clock is right again: all is there");
        assert_eq!(visits(&db).len(), 2);
        assert_eq!(expire_at(&mut db, ahead + 60 + DAY, 30), Some(1), "it stood a day");
        let mut db = Db::in_memory();
        db.apply(&visit("https://a.example", "A", T, 0)).unwrap();
        assert_eq!(expire_at(&mut db, T + 170 * DAY, 30), Some(1));
    }

    /// History as plain lists: each page's address, title, count and last visit by its key, and
    /// every visit.
    #[derive(Clone, Default)]
    struct Plain {
        pages: BTreeMap<String, HistoryEntry>,
        each: Vec<PlainVisit>,
        picks: Vec<Pick>,
    }
    type PlainVisit = (String, u64, Option<u64>);
    type PlainUndo = (Vec<HistoryEntry>, Vec<PlainVisit>, Vec<Pick>);

    impl Plain {
        fn visit(&mut self, url: &str, title: &str, at: u64, jar: u64) {
            let p = self.pages.entry(page_key(url).into()).or_insert_with(|| entry(url, "", 0, 0));
            (p.visits, p.last) = (p.visits + 1, at);
            if !title.is_empty() {
                p.title = title.into();
            }
            self.each.push((page_key(url).into(), at, Some(jar)));
        }

        fn import(&mut self, page: &HistoryEntry) {
            let key = page_key(&page.url).to_string();
            let p = self.pages.entry(key.clone()).or_insert_with(|| page.clone());
            (p.visits, p.last) = (p.visits.max(page.visits), p.last.max(page.last));
            if p.title.is_empty() {
                p.title = page.title.clone();
            }
            if page.last > 1 && !self.each.iter().any(|v| v.0 == key && v.1 == page.last) {
                self.each.push((key, page.last, None));
            }
        }

        /// Counts a page again after `lost` visits went; true when it has none.
        fn recount(&mut self, key: &str, lost: u32) -> bool {
            let left: Vec<u64> = self.each.iter().filter(|v| v.0 == key).map(|v| v.1).collect();
            let p = self.pages.get_mut(key).unwrap();
            (p.visits, p.last) = ((p.visits - lost.min(p.visits)).max(left.len() as u32), left.iter().copied().max().unwrap_or(1));
            p.visits == 0
        }

        fn forget(&mut self, visit: &PlainVisit) {
            let Some(i) = self.each.iter().position(|v| v == visit) else { return };
            self.each.remove(i);
            if self.recount(&visit.0, 1) {
                self.pages.remove(&visit.0);
                self.picks.retain(|p| p.page != visit.0);
            }
        }

        fn pick(&mut self, pick: Pick) {
            if self.pages.contains_key(&pick.page) {
                let same = |p: &Pick| p.typed == pick.typed && p.page == pick.page;
                self.picks.sort_by_key(|p| p.at);
                while self.picks.iter().filter(|p| same(p)).count() >= picks::SAME_MAX {
                    self.picks.remove(self.picks.iter().position(same).unwrap());
                }
                self.picks.push(pick);
            }
        }

        fn remove(&mut self, gone: &Gone) -> PlainUndo {
            let named: Vec<&str> = gone.urls.iter().map(|u| page_key(u)).collect();
            // Written apart from `Gone::takes`, which is under test here too.
            let takes = |key: &str, at: u64| {
                let mut spans: Vec<(u64, u64)> = gone.range.into_iter().collect();
                spans.extend(gone.visits.iter().filter(|(u, _)| page_key(u) == key).map(|v| v.1));
                named.contains(&key) || spans.iter().any(|s| (s.0..s.1).contains(&at))
            };
            let (out, kept) = self.each.drain(..).partition(|v| takes(&v.0, v.1));
            self.each = kept;
            let out: Vec<PlainVisit> = out;
            let mut undo = vec![];
            for (key, mut p) in self.pages.clone() {
                let lost = out.iter().filter(|v| v.0 == key).count() as u32;
                let whole = named.contains(&key.as_str()) || gone.range == Some(EVERYTHING) || (lost > 0 && !self.each.iter().any(|v| v.0 == key));
                if whole {
                    self.pages.remove(&key);
                } else if lost > 0 {
                    self.recount(&key, lost);
                    p.visits -= self.pages[&key].visits;
                } else {
                    continue;
                }
                undo.push(p);
            }
            let (picks, kept) = self.picks.drain(..).partition(|p| !self.pages.contains_key(&p.page) || takes(&p.page, p.at));
            self.picks = kept;
            (undo, out, picks)
        }

        fn expire(&mut self, cutoff: u64) -> usize {
            let before = self.clone();
            self.each.retain(|v| v.1 >= cutoff);
            for (key, page) in before.pages {
                let of = |all: &[PlainVisit]| all.iter().filter(|v| v.0 == key).cloned().collect::<Vec<_>>();
                let (had, left) = (of(&before.each), of(&self.each));
                if had.len() == left.len() {
                    continue;
                }
                let imported = |all: &[PlainVisit]| all.iter().any(|v| v.2.is_none());
                let elsewhere = if imported(&had) && !imported(&left) { 0 } else { page.visits.saturating_sub(had.len() as u32) };
                let p = self.pages.get_mut(&key).unwrap();
                p.visits = left.len() as u32 + elsewhere;
                p.last = left.iter().map(|v| v.1).max().unwrap_or(1);
                if left.is_empty() && elsewhere != 1 {
                    self.pages.remove(&key);
                }
            }
            self.picks.retain(|p| p.at >= cutoff && self.pages.contains_key(&p.page));
            before.each.len() - self.each.len()
        }

        fn undo(&mut self, (pages, each, picks): PlainUndo) {
            for page in pages {
                match self.pages.get_mut(page_key(&page.url)) {
                    Some(p) => {
                        (p.visits, p.last) = (p.visits + page.visits, p.last.max(page.last));
                        if p.title.is_empty() {
                            p.title = page.title;
                        }
                    }
                    None => drop(self.pages.insert(page_key(&page.url).into(), page)),
                }
            }
            self.each.extend(each);
            self.picks.extend(picks.into_iter().filter(|p| self.pages.contains_key(&p.page)));
        }
    }

    /// Any sequence of visits, titles, failed loads, imports, picks, pages removed, ranges cleared,
    /// Undos and expiries (with an Undo pending or not) leaves the same pages, titles, counts,
    /// dates, visits and picks as plain lists, no pick outlives its page, and no id
    /// ever names two pages. A clear takes as many pages as was counted. The browser's own list
    /// (`lointain_core::session`) holds the same after a visit, a title or an import, and nothing
    /// that is gone after a removal, before it is read again.
    #[test]
    fn any_sequence_agrees_with_a_plain_list() {
        let mut seed: u64 = 0x51_71_7E;
        let mut rnd = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let sorted = |mut h: Vec<HistoryEntry>| {
            h.sort_by(|a, b| a.url.cmp(&b.url));
            h
        };
        for round in 0..150 {
            let mut db = Db::in_memory();
            let (mut plain, mut list) = (Plain::default(), Vec::<HistoryEntry>::new());
            let mut undo: Option<(PlainUndo, Removed)> = None;
            let mut named = HashMap::new();
            let mut now = T;
            for step in 0..60 {
                now += rnd(3) * 900;
                let mut url = |slash: bool| format!("https://{}.example{}", rnd(8), if slash { "/" } else { "" });
                let (u, v) = (url(step % 2 == 0), url(step % 3 == 0));
                let title = ["", "One", "Two"][rnd(3) as usize];
                let what = rnd(18);
                let at = format!("round {round}, step {step} ({what})");
                // The browser's list is read again after these.
                let mut again = true;
                match what {
                    0..5 => {
                        let jar = rnd(3);
                        plain.visit(&u, title, now, jar);
                        session::visit(&mut list, &u, title, now, usize::MAX);
                        db.apply(&visit(&u, title, now, jar)).unwrap();
                        again = false;
                    }
                    5 => {
                        if let Some(p) = plain.pages.get_mut(page_key(&u)) {
                            p.title = title.into();
                        }
                        session::retitle(&mut list, &u, title);
                        db.apply(&Change::Retitle { url: u, title: title.into() }).unwrap();
                        again = false;
                    }
                    6 | 7 => {
                        // A visit whose load failed: most often the last one made.
                        let own: Vec<_> = plain.each.iter().filter(|v| v.2.is_some()).cloned().collect();
                        let Some(v) = own.len().checked_sub(1 + rnd(3) as usize).map(|i| own[i].clone()) else { continue };
                        plain.forget(&v);
                        session::forget_visit(&mut list, &v.0);
                        db.apply(&Change::Forget { url: v.0, at: v.1, jar: JarId(v.2.unwrap()) }).unwrap();
                    }
                    8 => {
                        let pages = vec![entry(&u, title, rnd(9) as u32 + 1, now - rnd(9000)), entry(&v, "Bookmark", 1, 1)];
                        pages.iter().for_each(|p| plain.import(p));
                        session::merge(&mut list, pages.clone());
                        db.apply(&Change::Import(pages)).unwrap();
                        again = false;
                    }
                    9..11 => {
                        let from = now - rnd(6) * 1800;
                        let gone = match rnd(7) {
                            0 => Gone::ALL,
                            1 => Gone::pages(vec![u, v]),
                            2 => Gone { urls: vec![u], ..Gone::span((from, now + 1)) },
                            // Ends before some visits: the dialog was open a while.
                            3 => Gone::span((from, from + 1800)),
                            // Rows of the History tab: a page's visits in one span, or in two.
                            4 => Gone { visits: vec![(u, (from, from + 1800))], ..Gone::default() },
                            5 => Gone { visits: vec![(u.clone(), (from, from + 1800)), (v, (from, now + 1)), (u, (now - 600, now + 1))], ..Gone::default() },
                            _ => Gone::span((from, now + 1)),
                        };
                        let counted = gone.range.map(|span| db.reach(span).unwrap());
                        let out = plain.remove(&gone);
                        session::remove(&mut list, &gone);
                        let into = Removed::default();
                        db.apply(&Change::Remove { gone: gone.clone(), into: into.clone() }).unwrap();
                        if let (Some(c), true) = (counted, gone.urls.is_empty() && gone.visits.is_empty()) {
                            assert_eq!(c.pages, out.0.len(), "{at}: the count");
                            assert!(c.stay <= out.0.iter().filter(|p| plain.pages.contains_key(page_key(&p.url))).count(), "{at}: those that stay");
                        }
                        undo = Some((out, into));
                    }
                    14.. => {
                        let p = picked(&u, ["a", "on"][rnd(2) as usize], now);
                        plain.pick(p.clone());
                        db.apply(&Change::Pick(p)).unwrap();
                        again = false;
                    }
                    13 => {
                        let cutoff = now - rnd(10) * 1800;
                        let before = plain.picks.len();
                        let tx = db.conn.transaction().unwrap();
                        assert_eq!(expire(&tx, int(cutoff)).unwrap(), (plain.expire(cutoff), before - plain.picks.len()), "{at}: how many");
                        tx.commit().unwrap();
                    }
                    _ => {
                        if let Some((out, removed)) = undo.take() {
                            plain.undo(out);
                            db.apply(&Change::PutBack(removed)).unwrap();
                        }
                    }
                }
                let pages = sorted(db.pages(1000).unwrap());
                assert_eq!(pages, sorted(plain.pages.values().cloned().collect()), "{at}");
                if again {
                    assert!(list.iter().all(|h| what > 10 || plain.pages.contains_key(page_key(&h.url))), "{at}: the list holds what is gone");
                    list = db.pages(1000).unwrap();
                }
                assert_eq!(sorted(list.clone()), pages, "{at}: the browser's list");
                let mut want: Vec<_> = plain.each.iter().map(|(key, at, jar)| (key.clone(), *at as i64, jar.map(|j| j as i64))).collect();
                let mut got = vec![];
                for (id, url, when, jar) in visits(&db) {
                    let key = page_key(&url).to_string();
                    assert_eq!(*named.entry(id).or_insert(key.clone()), key, "{at}: id {id} names two pages");
                    got.push((key, when, jar));
                }
                want.sort();
                got.sort();
                assert_eq!(got, want, "{at}: the visits");
                let each = |picks: &[Pick]| {
                    let mut each: Vec<_> = picks.iter().map(|p| (p.page.clone(), p.typed.clone(), p.at)).collect();
                    each.sort();
                    each
                };
                assert_eq!(each(&db.picks(1000).unwrap()), each(&plain.picks), "{at}: the picks");
            }
        }
    }

    /// The file: only its owner reads it, a visit is there without a close (as after a kill), and
    /// what is removed leaves no trace in it or its log.
    #[test]
    fn a_visit_survives_a_kill_and_a_removal_leaves_no_trace() {
        let d = dir("trace");
        let (mut db, problem) = Db::open_or_replace(&d.join(FILE));
        assert!(problem.is_none());
        for i in 0..400 {
            db.apply(&visit(&format!("https://site{i}.example/secret-{i}-{}", "x".repeat(i % 90)), "A secret title", T + i as u64, 0)).unwrap();
        }
        assert!(holds(&d, "secret-7-"));
        for f in std::fs::read_dir(&d).unwrap().flatten() {
            assert_eq!(f.metadata().unwrap().permissions().mode() & 0o077, 0, "{:?} is for its owner only", f.path());
        }
        // A copy of the files as a killed app would leave them.
        let killed = dir("killed");
        for f in [FILE, "history.db-wal"] {
            std::fs::copy(d.join(f), killed.join(f)).unwrap();
        }
        assert_eq!(Db::open_or_replace(&killed.join(FILE)).0.pages(1000).unwrap().len(), 400);

        let some = (0..400).filter(|i| i % 3 == 0).map(|i| format!("https://site{i}.example/secret-{i}-{}", "x".repeat(i % 90))).collect();
        db.apply(&Change::Remove { gone: Gone::pages(some), into: Removed::default() }).unwrap();
        assert!(!holds(&d, "secret-9-") && holds(&d, "secret-10-"), "a removed page is gone, the others are not");
        assert_eq!(expire_at(&mut db, T + 200 + DAY, 1), Some(133));
        assert!(!holds(&d, "secret-100-") && !holds(&d, "secret-199-") && holds(&d, "secret-200-"), "nor is one past its time");
        db.apply(&Change::Remove { gone: Gone::ALL, into: Removed::default() }).unwrap();
        assert!(!holds(&d, "secret"), "cleared: no address and no title is left");
        for d in [d, killed] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    /// What was typed goes with its page, with the time it was typed in, with age, and once it has
    /// faded; each time from the file and its log, and only that.
    #[test]
    fn what_was_typed_leaves_no_trace_once_it_goes() {
        let d = dir("typed");
        let (mut db, _) = Db::open_or_replace(&d.join(FILE));
        let page = |i: u64| format!("https://{i}.example");
        let start = T - 400 * DAY;
        for (i, at) in [start, T, T, T, T - 20 * DAY].into_iter().enumerate() {
            db.apply(&visit(&page(i as u64), "", at, 0)).unwrap();
        }
        let pick = |db: &mut Db, page: &str, typed: &str, at: u64| db.apply(&Change::Pick(picked(page, typed, at))).unwrap();
        for (i, typed, at) in [(1, "zz-faded", T - 181 * DAY), (1, "zz-expired", T - 40 * DAY), (1, "zz-named", T), (2, "zz-older", T - 20), (2, "zz-within", T + 10), (3, "zz-stays", T + 5)] {
            pick(&mut db, &page(i), typed, at);
        }
        let left = || ["zz-faded", "zz-expired", "zz-named", "zz-older", "zz-within", "zz-stays"].into_iter().filter(|t| holds(&d, t)).collect::<Vec<_>>();
        assert_eq!(left(), ["zz-expired", "zz-named", "zz-older", "zz-within", "zz-stays"], "one older than half a year goes with the next pick");
        assert_eq!(expire_at(&mut db, T, 30), Some(1));
        assert_eq!(left(), ["zz-named", "zz-older", "zz-within", "zz-stays"]);
        let into = Removed::default();
        db.apply(&Change::Remove { gone: Gone::pages(vec![page(1)]), into: into.clone() }).unwrap();
        assert_eq!(left(), ["zz-older", "zz-within", "zz-stays"]);
        // Its page was visited before the range: only the pick goes.
        db.apply(&Change::Remove { gone: Gone::span((T + 8, T + 20)), into: Removed::default() }).unwrap();
        assert_eq!(left(), ["zz-older", "zz-stays"]);
        assert_eq!(db.pages(10).unwrap().len(), 3);
        db.apply(&Change::PutBack(into)).unwrap();
        assert_eq!(left(), ["zz-named", "zz-older", "zz-stays"], "an Undo brings back what it took");
        db.apply(&Change::Remove { gone: Gone::ALL, into: Removed::default() }).unwrap();
        assert!(left().is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A file from before picks keeps every page, with its id, and every visit, and takes picks
    /// from then on.
    #[test]
    fn a_file_of_format_1_is_upgraded_with_its_visits() {
        let d = dir("upgrade");
        let old = Connection::open(d.join(FILE)).unwrap();
        old.execute_batch(TABLES).unwrap();
        old.execute_batch(&format!(
            "INSERT INTO page VALUES (3, 'https://a.example', 'https://a.example/', 'A', 7, {T}), (9, 'https://b.example/x', 'https://b.example/x', 'B', 1, 1);
             INSERT INTO visit (page, at, jar) VALUES (3, {}, NULL), (3, {T}, 2);",
            T - 9
        ))
        .unwrap();
        drop(old);
        for again in [false, true] {
            let (mut db, problem) = Db::open_or_replace(&d.join(FILE));
            assert_eq!(problem, None);
            assert_eq!(db.pages(10).unwrap(), [entry("https://b.example/x", "B", 1, 1), entry("https://a.example/", "A", 7, T)]);
            let (t, a) = (T as i64, "https://a.example/".to_string());
            assert_eq!(visits(&db), [(3, a.clone(), t - 9, None), (3, a, t, Some(2))]);
            assert_eq!(db.conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), FORMAT);
            let pick = picked("https://a.example/", "a", T);
            assert_eq!(db.picks(10).unwrap(), if again { vec![pick.clone()] } else { vec![] });
            if !again {
                db.apply(&Change::Pick(pick)).unwrap();
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Through the browser: a pick is remembered for a page of the history, never from private
    /// browsing, and the list in memory is the database's after a removal and its Undo.
    #[test]
    fn a_pick_is_remembered_for_pages_only_and_never_in_private() {
        let mut s = State::demo();
        s.use_history(HistoryStore::in_memory(&[entry("https://a.example/", "A", 3, T), entry("https://b.example/x", "B", 3, T)]));
        let revision = s.history_store.revision();
        for _ in 0..7 {
            s.record_pick(" Al  pha", "https://a.example");
        }
        s.record_pick("b", "https://b.example/x");
        s.record_pick("c", "https://not-visited.example/");
        s.record_pick("  ", "https://a.example");
        assert_eq!(s.history_store.revision(), revision, "the History tab has nothing to read again");
        let typed = |s: &State| s.picks.iter().map(|p| (p.typed.clone(), p.page.clone())).collect::<Vec<_>>();
        let alpha = ("al pha".to_string(), "https://a.example".to_string());
        let mut all = vec![alpha.clone(); picks::SAME_MAX];
        all.push(("b".into(), "https://b.example/x".into()));
        assert_eq!(typed(&s), all);
        assert_eq!(s.check_history(), Vec::<String>::new());
        let removed = s.take_history(Gone::pages(vec!["https://b.example/x".into()]));
        assert_eq!(typed(&s), all[..picks::SAME_MAX]);
        s.put_back_history(removed);
        assert_eq!(typed(&s), all);
        s.open_private();
        s.record_pick("secret", "https://a.example");
        assert_eq!((typed(&s), s.check_history()), (all, vec![]));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_set_aside_and_a_new_one_starts() {
        let d = dir("damaged");
        let db = d.join(FILE);
        let open = || Db::open_or_replace(&db);
        let aside = || std::fs::read_dir(&d).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("history.broken-")).count();
        // Not a database; a database with other tables; a page overwritten in the middle.
        std::fs::write(&db, "not a database, but long enough to have a header to look at, or so it seems").unwrap();
        let (mut now, problem) = open();
        assert!(problem.is_some_and(|p| p.contains("kept as history.broken-")));
        assert_eq!(aside(), 1);
        now.apply(&visit("https://a.example", "A", T, 0)).unwrap();
        now.conn.execute_batch("DROP TABLE visit; DROP TABLE page").unwrap();
        drop(now);
        assert!(open().1.is_some(), "its tables are gone");
        let mut now = open().0;
        for i in 0..500 {
            now.apply(&visit(&format!("https://{i}.example"), "A", T + i, 0)).unwrap();
        }
        drop(now);
        let mut bytes = std::fs::read(&db).unwrap();
        let half = bytes.len() / 2;
        bytes[4096..half].fill(0xA5);
        std::fs::write(&db, bytes).unwrap();
        let (mut now, problem) = open();
        assert!(problem.is_some() && now.pages(10).unwrap().is_empty());
        now.apply(&visit("https://b.example", "B", T, 0)).unwrap();
        drop(now);
        assert_eq!(open().0.pages(10).unwrap().len(), 1, "the new file is used from then on");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_opened_is_left_alone_and_said() {
        let d = dir("newer");
        let db = d.join(FILE);
        Db::open_or_replace(&db).0.conn.execute_batch("PRAGMA user_version = 99").unwrap();
        let (mut now, problem) = Db::open_or_replace(&db);
        assert!(problem.is_some_and(|p| p.contains("a newer Lointain wrote it")));
        now.apply(&visit("https://a.example", "A", T, 0)).unwrap();
        assert_eq!(now.pages(10).unwrap().len(), 1, "history works for this run");
        let format: i64 = Connection::open(&db).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(format, 99);
        assert!(Db::open_or_replace(&d.join("no/such/folder/history.db")).1.is_some());
        std::fs::remove_dir_all(d).unwrap();
    }

    // ---- Through the browser: visits, failures, redirects ----------------------------------------

    /// Through the browser: each visit has its Space's jar, and nothing private gets in.
    #[test]
    fn a_visit_has_its_spaces_jar_and_a_private_one_is_not_kept() {
        let mut s = State::demo();
        s.use_history(HistoryStore::in_memory(&[]));
        let work = s.b.new_space("Errands");
        let jar = s.b.space_jar(work).unwrap().0 as i64;
        let first = s.b.spaces[0].id;
        for space in [first, work] {
            s.b.switch_space(space).unwrap();
            s.open_tab("https://a.example/");
        }
        s.open_private();
        s.open_tab("https://secret.example/");
        let private = s.b.current().active.unwrap();
        assert!(s.b.is_private(private));
        s.record_visit(private, "https://secret.example/again", "Secret");
        s.record_visit(private, "https://a.example/", "Secret");
        s.retitle_history(private, "https://a.example/", "Secret");
        s.visit_failed(private, "https://a.example/");
        s.visit_owed(private);
        s.visit_owed_is_due(private);
        let Link::Here(db) = &s.history_store.link else { panic!("tests have a database in memory") };
        let got: Vec<_> = visits(&db.borrow()).into_iter().map(|(_, url, _, jar)| (url, jar)).collect();
        assert_ne!(jar, 0);
        assert_eq!(got, [("https://a.example/".to_string(), Some(0)), ("https://a.example/".to_string(), Some(jar))]);
        assert!(s.check_history().is_empty() && s.history[0].title.is_empty(), "{:?}", s.history);
    }

    /// A tab opened on an address makes its visit before Chromium says anything of the load: that
    /// one goes when the load fails, and stays once the load has ended.
    #[test]
    fn a_tab_opened_on_a_dead_address_leaves_no_trace() {
        let mut s = State::demo();
        s.use_history(HistoryStore::in_memory(&[]));
        let tell = |s: &mut State, e| s.on_engine(e, &mut rune::Tx::default());
        for (url, loads) in [("https://dead.example/", false), ("https://a.example/", true)] {
            s.open_tab(url);
            let tab = s.b.current().active.unwrap().0;
            let loading = |loading| lointain_engine::Event::Loading { tab: tab_page(tab), loading, back: false, forward: false, secure: true };
            tell(&mut s, loading(true));
            if loads {
                tell(&mut s, loading(false));
            }
            assert_eq!(s.history.len(), 1);
            tell(&mut s, lointain_engine::Event::LoadFailed(tab_page(tab), url.into()));
            assert_eq!(s.history.len(), usize::from(loads), "{url}");
        }
        assert!(s.check_history().is_empty());
    }

    /// A tab opened on an address that redirects makes one visit, of the page it ends on. What
    /// comes after that page, still loading or not, is a visit more.
    #[test]
    fn a_redirect_in_a_new_tab_is_one_visit() {
        use lointain_engine::Event as E;
        let (old, new) = ("https://old.example/", "https://new.example/home");
        let opened = |url: &str, before: &[HistoryEntry], then: &[E]| {
            let mut s = State::demo();
            s.use_history(HistoryStore::in_memory(before));
            s.open_tab(url);
            let tab = s.b.current().active.unwrap().0;
            s.record_pick("typed", url);
            let loading = |loading| E::Loading { tab: tab_page(tab), loading, back: false, forward: false, secure: true };
            for e in std::iter::once(loading(true)).chain(then.iter().cloned().map(|e| match e {
                E::Url(_, u) => E::Url(tab_page(tab), u),
                E::LoadFailed(_, u) => E::LoadFailed(tab_page(tab), u),
                other => other,
            })) {
                s.on_engine(e, &mut rune::Tx::default());
            }
            assert_eq!(s.check_history(), Vec::<String>::new());
            let mut pages: Vec<_> = s.history.iter().map(|h| (h.url.clone(), h.visits)).collect();
            pages.sort();
            (pages, s.picks.len())
        };
        let url = |u: &str| E::Url(tab_page(0), u.into());
        let page = |u: &str, visits: u32| (u.to_string(), visits);
        assert_eq!(opened(old, &[], &[url(new), url(new)]).0, [page(new, 1)]);
        // Its earlier visits stay, and what was picked for it.
        assert_eq!(opened(old, &[entry(old, "Old", 3, T)], &[url(new)]), (vec![page(new, 1), page(old, 3)], 1));
        // Chromium's own spelling of the address is no redirect.
        assert_eq!(opened("https://old.example", &[], &[url(old), url(old)]), (vec![page("https://old.example", 1)], 1));
        // The page was there, then sent the tab on by itself.
        assert_eq!(opened(old, &[], &[url(old), url(new)]).0, [page(new, 1), page(old, 1)]);
        assert_eq!(opened(old, &[], &[url(new), url(old)]).0, [page(new, 1), page(old, 1)]);
        // Redirected to an address that is dead.
        assert_eq!(opened(old, &[], &[E::LoadFailed(tab_page(0), new.into()), url(new)]).0, []);
    }

    /// The list holds the newest pages; the database all of them. Clearing reaches both, and older
    /// pages then take the room, without one removed while they were on their way.
    #[test]
    fn a_full_list_is_filled_again_after_a_removal() {
        let mut s = State::demo();
        let all: Vec<_> = (0..HISTORY_CAP as u64 + 100).map(|i| entry(&format!("https://{i}.example"), "", 1, T + i)).collect();
        s.use_history(HistoryStore::in_memory(&all));
        assert_eq!((s.history.len(), s.history[0].last), (HISTORY_CAP, T + 100), "the newest, oldest first");
        let newest = |n: u64| (T + HISTORY_CAP as u64 + 100 - n, u64::MAX);
        s.take_history(Gone::span(newest(10)));
        assert_eq!((s.history.len(), s.history[0].last), (HISTORY_CAP, T + 90));
        s.take_history(Gone::pages(vec!["https://95.example".into()]));
        assert_eq!((s.history.len(), s.history[0].last), (HISTORY_CAP, T + 89));
        assert!(s.history.is_sorted_by_key(|h| h.last) && !s.history.iter().any(|h| h.url == "https://95.example"));
        s.take_history(Gone::ALL);
        assert!(s.history.is_empty() && s.history_store.pages().is_empty(), "everything means the older ones too");
    }

    /// A list on its way when something else changes is read again, and one that cannot be read
    /// leaves the browser what it has.
    #[test]
    fn a_list_on_its_way_never_brings_back_what_changed_since() {
        let d = dir("refill");
        let mut s = State::demo();
        s.use_history(HistoryStore::open(&d));
        s.import_history((0..3).map(|i| entry(&format!("https://{i}.example"), "", 1, T + i)).collect());
        s.record_pick("zero", "https://0.example");
        s.record_pick("one", "https://1.example");
        // Nothing is written until this is let go.
        let other = Connection::open(d.join(FILE)).unwrap();
        while other.query_row("SELECT count(*) FROM page", [], |r| r.get::<_, i64>(0)).unwrap() < 3 || other.query_row("SELECT count(*) FROM pick", [], |r| r.get::<_, i64>(0)).unwrap() < 2 {
            std::thread::sleep(Duration::from_millis(5));
        }
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        s.take_history(Gone::pages(vec!["https://0.example".into()]));
        assert!(!poll(&mut s) && s.history.len() == 2, "gone at once, with no word from the database yet");
        assert_eq!(s.picks.iter().map(|p| p.typed.as_str()).collect::<Vec<_>>(), ["one"], "and what was typed for it");
        s.open_tab("https://new.example/");
        other.execute_batch("COMMIT").unwrap();
        while !poll(&mut s) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(s.history.iter().map(|h| h.url.as_str()).collect::<Vec<_>>(), ["https://1.example", "https://2.example", "https://new.example/"]);
        s.history_store.close(Duration::from_secs(20));
        s.refill_history();
        assert!(!poll(&mut s) && s.history.len() == 3, "no answer empties no list");
        std::fs::remove_dir_all(d).unwrap();
    }

    /// The start screen's pages: this jar's, newest visit first, each once, and only those with a
    /// title. Neither another jar's visit nor an imported one brings a page there or moves it up.
    #[test]
    fn a_jars_recent_pages_are_its_own_newest_first() {
        let mut db = Db::in_memory();
        let page = |i: u64| format!("https://{i}.example");
        for i in 0..RECENTS as u64 + 2 {
            db.apply(&visit(&page(i), "P", T + i, 1)).unwrap();
        }
        db.apply(&visit(&page(2), "P", T + 20, 1)).unwrap();
        db.apply(&visit("https://untitled.example", "", T + 30, 1)).unwrap();
        db.apply(&visit("https://other.example", "Other", T + 40, 2)).unwrap();
        db.apply(&visit(&page(3), "P", T + 50, 2)).unwrap();
        db.apply(&Change::Import(vec![entry("https://imported.example", "Imported", 5, T + 60)])).unwrap();
        let alive = Arc::new(());
        let of = |jar: u64| db.recents(JarId(jar), &Wanted(Arc::downgrade(&alive))).unwrap().unwrap().into_iter().map(|r| r.url).collect::<Vec<_>>();
        assert_eq!(of(1), [2, 7, 6, 5, 4, 3].map(page));
        assert_eq!(of(2), [page(3), "https://other.example".into()]);
        assert!(of(3).is_empty());
    }

    /// Damage found while running: the visit that met it still lands, in the new file.
    #[test]
    fn the_thread_replaces_a_file_found_damaged_later_and_close_waits_for_the_last_write() {
        let d = dir("thread");
        let mut store = HistoryStore::open(&d);
        store.send(visit("https://a.example", "A", T, 0));
        store.close(Duration::from_secs(20));
        store.send(visit("https://late.example", "", T, 0));
        assert!(!d.join("history.db-wal").exists(), "closed: the log is folded in");

        // The visits' first page, which the start does not read.
        let at: usize = Connection::open(d.join(FILE)).unwrap().query_row("SELECT rootpage FROM sqlite_schema WHERE name = 'visit'", [], |r| r.get::<_, i64>(0)).unwrap() as usize;
        let mut bytes = std::fs::read(d.join(FILE)).unwrap();
        bytes[(at - 1) * 4096..at * 4096].fill(0xA5);
        std::fs::write(d.join(FILE), bytes).unwrap();
        let mut store = HistoryStore::open(&d);
        assert_eq!((store.pages().len(), store.problem()), (1, None));
        store.send(visit("https://b.example", "B", T, 0));
        store.close(Duration::from_secs(20));

        let mut again = HistoryStore::open(&d);
        assert_eq!(again.pages(), [entry("https://b.example", "B", 1, T)]);
        again.close(Duration::from_secs(20));
        assert!(std::fs::read_dir(&d).unwrap().flatten().any(|f| f.file_name().to_string_lossy().starts_with("history.broken-")));
        std::fs::remove_dir_all(d).unwrap();
    }
}
