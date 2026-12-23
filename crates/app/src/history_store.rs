//! Browsing history on disk: `history.db`, a SQLite file with every page visited and every visit.
//!
//! One thread owns the connection. The UI tells it what changed and never waits for it, except to
//! read the list at start ([`State::use_history`]) and for the last write at quit
//! ([`HistoryStore::close`]). [`State::history`] stays the list the browser reads: the newest
//! [`session::HISTORY_CAP`] pages. The methods here change both, by the same rules (the list's are
//! in `lointain_core::session`), and are the only ones that may.
//!
//! A page older than the list that is visited again counts from one there, and in full again at the
//! next start.
//!
//! - `page.id` is never given to another page, even after a removal: other tables may point to it.
//! - `visit.jar` is the login jar of the Space the page was visited in ([`lointain_core::JarId`]:
//!   Space ids change at every start), or NULL for a visit imported from another browser.
//! - `page.visits` counts more than the `visit` rows for an imported page: the other browser's
//!   count comes along, its visits but the last do not. A bookmark has a page and no visit.
//! - Private browsing never gets here: its tabs have no jar ([`lointain_core::Browser::tab_jar`]).
//!
//! Tests and headless scenes have the same database in memory, which answers at once and writes
//! no file ([`HistoryStore::in_memory`]).

use std::cell::RefCell;
use std::io::ErrorKind;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use lointain_core::commands::HistoryEntry;
use lointain_core::history::EPOCH_TIMESTAMP_MIN;
use lointain_core::session::{self, Gone, HISTORY_CAP, page_key};
use lointain_core::{JarId, TabId};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Transaction, params};

use crate::state::State;

pub const FILE: &str = "history.db";

/// The tables' format (`PRAGMA user_version`). A file with a higher one is left alone.
const FORMAT: i64 = 1;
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

/// How long a write waits for another program that has the file locked (a backup, a database tool).
const LOCKED: Duration = Duration::from_secs(5);

// ---- What the UI holds --------------------------------------------------------------------------

pub struct HistoryStore {
    link: Link,
    /// The newest pages, asked for after a removal from a full list: older ones take the room.
    refill: Option<mpsc::Receiver<Vec<HistoryEntry>>>,
}

enum Link {
    Thread { tx: mpsc::Sender<Msg>, problems: mpsc::Receiver<String> },
    Here(Box<RefCell<Db>>),
    Closed,
}

enum Msg {
    Do(Change),
    Pages(mpsc::Sender<Vec<HistoryEntry>>),
    Close(mpsc::Sender<()>),
}

enum Change {
    Visit { url: String, title: String, at: u64, jar: JarId },
    Retitle { url: String, title: String },
    Forget { url: String },
    Import(Vec<HistoryEntry>),
    Remove { gone: Gone, into: Removed },
    PutBack(Removed),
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

#[derive(Debug)]
struct RemovedPage {
    id: i64,
    url: String,
    title: String,
    visits: i64,
    last: i64,
    /// When, and in which jar.
    each: Vec<(i64, Option<i64>)>,
}

impl HistoryStore {
    /// Opens `history.db` in `dir`, on its own thread.
    pub fn open(dir: &Path) -> HistoryStore {
        let path = dir.join(FILE);
        let (tx, rx) = mpsc::channel();
        let (problem_tx, problems) = mpsc::channel();
        std::thread::Builder::new().name("lointain-history".into()).spawn(move || run(&path, &rx, &problem_tx)).expect("history thread");
        HistoryStore { link: Link::Thread { tx, problems }, refill: None }
    }

    /// A database in memory holding `pages`, for tests and headless scenes.
    pub fn in_memory(pages: &[HistoryEntry]) -> HistoryStore {
        let mut db = Db::in_memory();
        db.apply(&Change::Import(pages.to_vec())).expect("a database in memory takes pages");
        HistoryStore { link: Link::Here(Box::new(RefCell::new(db))), refill: None }
    }

    fn send(&self, change: Change) {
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

    /// Asks for the newest pages, oldest first as [`State::history`] has them.
    fn ask_pages(&self) -> mpsc::Receiver<Vec<HistoryEntry>> {
        let (tx, rx) = mpsc::channel();
        match &self.link {
            Link::Thread { tx: thread, .. } => drop(thread.send(Msg::Pages(tx))),
            Link::Here(db) => drop(tx.send(db.borrow().pages(HISTORY_CAP).unwrap_or_default())),
            Link::Closed => {}
        }
        rx
    }

    /// The newest pages, once everything sent before is written. Waits: for the start, and tests.
    pub fn pages(&self) -> Vec<HistoryEntry> {
        self.ask_pages().recv().unwrap_or_default()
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
        self.history = store.pages();
        self.history_store = store;
    }

    /// Where the list and the database differ, for tests: nowhere, while the list has room.
    pub fn check_history(&self) -> Vec<String> {
        let lines = |pages: &[HistoryEntry]| pages.iter().map(|h| format!("{h:?}")).collect::<std::collections::BTreeSet<_>>();
        lines(&self.history).symmetric_difference(&lines(&self.history_store.pages())).cloned().collect()
    }

    /// Records a visit in tab `id`, now. Nothing for a private tab.
    pub(crate) fn record_visit(&mut self, id: TabId, url: &str, title: &str) {
        let Some(jar) = self.b.tab_jar(id) else { return };
        if !session::recordable(url) {
            return;
        }
        let at = session::unix_now_secs();
        session::visit(&mut self.history, url, title, at, HISTORY_CAP);
        self.history_store.send(Change::Visit { url: url.into(), title: title.into(), at, jar });
    }

    /// The page in tab `id` says its title. Nothing for a private tab.
    pub(crate) fn retitle_history(&mut self, id: TabId, url: &str, title: &str) {
        if self.b.tab_jar(id).is_some() {
            session::retitle(&mut self.history, url, title);
            self.history_store.send(Change::Retitle { url: url.into(), title: title.into() });
        }
    }

    /// Drops a page that failed to load in tab `id`. Nothing for a private tab.
    pub(crate) fn forget_history(&mut self, id: TabId, url: &str) {
        if self.b.tab_jar(id).is_some() {
            session::forget(&mut self.history, url);
            self.history_store.send(Change::Forget { url: url.into() });
            if self.history_store.refill.is_some() {
                self.refill_history();
            }
        }
    }

    /// Merges pages brought from another browser.
    pub(crate) fn import_history(&mut self, pages: Vec<HistoryEntry>) {
        self.history_store.send(Change::Import(pages.clone()));
        session::merge(&mut self.history, pages);
    }

    /// Takes `gone` out, and returns what [`State::put_back_history`] needs to undo it: the pages
    /// that were in the list, and what the database held.
    pub(crate) fn take_history(&mut self, gone: Gone) -> (Vec<HistoryEntry>, Removed) {
        let full = self.history.len() >= HISTORY_CAP;
        let entries = session::remove(&mut self.history, &gone);
        let removed = Removed::default();
        self.history_store.send(Change::Remove { gone, into: removed.clone() });
        if full || self.history_store.refill.is_some() {
            self.refill_history();
        }
        (entries, removed)
    }

    pub(crate) fn put_back_history(&mut self, entries: Vec<HistoryEntry>, removed: Removed) {
        session::restore_entries(&mut self.history, entries);
        self.history_store.send(Change::PutBack(removed));
    }

    /// Asks for the newest pages again. An earlier answer still on its way is dropped: it may hold
    /// a page removed since.
    fn refill_history(&mut self) {
        self.history_store.refill = Some(self.history_store.ask_pages());
    }
}

/// Takes the database's answers and problems, when there are some. True when the list changed.
pub fn poll(s: &mut State) -> bool {
    let problem = s.history_store.problem();
    let told = problem.is_some();
    if let Some(p) = problem {
        s.warn(p);
    }
    let Some(rx) = &s.history_store.refill else { return told };
    match rx.try_recv() {
        Ok(pages) => {
            session::merge(&mut s.history, pages);
            s.history.sort_by_key(|h| h.last);
        }
        Err(mpsc::TryRecvError::Empty) => return told,
        Err(mpsc::TryRecvError::Disconnected) => {}
    }
    s.history_store.refill = None;
    true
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
            Msg::Pages(tx) => {
                let pages = db.pages(HISTORY_CAP).unwrap_or_else(|e| {
                    eprintln!("lointain: history: {e}");
                    vec![]
                });
                let _ = tx.send(pages);
            }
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
        if format == 0 {
            let tx = conn.transaction()?;
            tx.execute_batch(TABLES)?;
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
                visits: u32::try_from(r.get::<_, i64>(2)?).unwrap_or(u32::MAX),
                last: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
            })
        })?;
        let mut pages = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        pages.reverse();
        Ok(pages)
    }

    /// Makes one change, whole or not at all.
    fn apply(&mut self, change: &Change) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        let mut taken = None;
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
            Change::Forget { url } => {
                tx.prepare_cached("DELETE FROM page WHERE key = ?1")?.execute([page_key(url)])?;
            }
            Change::Import(pages) => pages.iter().try_for_each(|p| import(&tx, p))?,
            Change::Remove { gone, into } => taken = Some((remove(&tx, gone)?, into)),
            Change::PutBack(removed) => {
                let pages = removed.0.lock().unwrap();
                pages.iter().try_for_each(|p| put_back(&tx, p))?;
            }
        }
        tx.commit()?;
        if let Some((pages, into)) = taken {
            *into.0.lock().unwrap() = pages;
            // The log still holds the pages as they were: empty it too.
            self.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        }
        Ok(())
    }
}

fn add_visit(tx: &Transaction, page: i64, at: i64, jar: Option<i64>) -> rusqlite::Result<()> {
    tx.prepare_cached("INSERT INTO visit (page, at, jar) VALUES (?1, ?2, ?3)")?.execute(params![page, at, jar])?;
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

/// Takes out the pages [`session::remove`] would, with all their visits.
fn remove(tx: &Transaction, gone: &Gone) -> rusqlite::Result<Vec<RemovedPage>> {
    let mut ids: Vec<i64> = vec![];
    let mut by_key = tx.prepare_cached("SELECT id FROM page WHERE key = ?1")?;
    for url in &gone.urls {
        ids.extend(by_key.query_row([page_key(url)], |r| r.get::<_, i64>(0)).optional()?);
    }
    if let Some((from, to)) = gone.range {
        let mut in_range = tx.prepare_cached("SELECT id FROM page WHERE last >= ?1 AND last < ?2")?;
        for id in in_range.query_map([int(from), int(to)], |r| r.get(0))? {
            ids.push(id?);
        }
    }
    ids.sort_unstable();
    ids.dedup();
    let mut page = tx.prepare_cached("DELETE FROM page WHERE id = ?1 RETURNING url, title, visits, last")?;
    let mut each = tx.prepare_cached("SELECT at, jar FROM visit WHERE page = ?1 ORDER BY id")?;
    ids.into_iter()
        .map(|id| {
            let each = each.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            page.query_row([id], |r| Ok(RemovedPage { id, url: r.get(0)?, title: r.get(1)?, visits: r.get(2)?, last: r.get(3)?, each }))
        })
        .collect()
}

/// As [`session::restore_entries`]: under its old id, or added to the page if visited since.
fn put_back(tx: &Transaction, p: &RemovedPage) -> rusqlite::Result<()> {
    let page: i64 = tx
        .prepare_cached(
            "INSERT INTO page (id, key, url, title, visits, last) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (key) DO UPDATE SET visits = visits + excluded.visits, last = max(last, excluded.last), title = iif(title = '', excluded.title, title)
             RETURNING id",
        )?
        .query_row(params![p.id, page_key(&p.url), p.url, p.title, p.visits, p.last], |r| r.get(0))?;
    p.each.iter().try_for_each(|&(at, jar)| add_visit(tx, page, at, jar))
}

/// Moves a file that cannot be read, and its log, out of the way. Returns its new name.
fn set_aside(path: &Path) -> std::io::Result<String> {
    let name = format!("history.broken-{}.db", session::unix_now_secs());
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
        db.apply(&Change::Forget { url: "https://a.example/".into() }).unwrap();
        assert_eq!((db.pages(10).unwrap().len(), visits(&db).len()), (1, 2), "a failed page goes with its visits");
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

    /// Any sequence of changes leaves the same pages, titles, counts and dates as the plain list
    /// (`lointain_core::session`, never cut short here), and the same visits as a plain list of
    /// them; removals return the same pages, and no id ever names two pages.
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
        type Visit = (String, u64, Option<u64>);
        for round in 0..150 {
            let mut db = Db::in_memory();
            let (mut list, mut each): (Vec<HistoryEntry>, Vec<Visit>) = (vec![], vec![]);
            let mut undo: Option<(Vec<HistoryEntry>, Vec<Visit>, Removed)> = None;
            let mut named = std::collections::HashMap::new();
            let mut now = T;
            for step in 0..60 {
                now += rnd(3) * 900;
                let mut url = |slash: bool| format!("https://{}.example{}", rnd(8), if slash { "/" } else { "" });
                let (u, v) = (url(step % 2 == 0), url(step % 3 == 0));
                let title = ["", "One", "Two"][rnd(3) as usize];
                let has = |x: &str, y: &str| page_key(x) == page_key(y);
                let what = rnd(12);
                match what {
                    0..5 => {
                        let jar = rnd(3);
                        session::visit(&mut list, &u, title, now, usize::MAX);
                        each.push((u.clone(), now, Some(jar)));
                        db.apply(&visit(&u, title, now, jar)).unwrap();
                    }
                    5 => {
                        session::retitle(&mut list, &u, title);
                        db.apply(&Change::Retitle { url: u, title: title.into() }).unwrap();
                    }
                    6 => {
                        session::forget(&mut list, &u);
                        each.retain(|x| !has(&x.0, &u));
                        db.apply(&Change::Forget { url: u }).unwrap();
                    }
                    7 => {
                        let pages = vec![entry(&u, title, rnd(9) as u32 + 1, now - rnd(9000)), entry(&v, "Bookmark", 1, 1)];
                        session::merge(&mut list, pages.clone());
                        if !each.iter().any(|x| has(&x.0, &u) && x.1 == pages[0].last) {
                            each.push((u, pages[0].last, None));
                        }
                        db.apply(&Change::Import(pages)).unwrap();
                    }
                    8..10 => {
                        let gone = match rnd(4) {
                            0 => Gone::ALL,
                            1 => Gone::pages(vec![u, v]),
                            _ => Gone { urls: vec![u], range: Some((now - rnd(4) * 1800, now + 1)) },
                        };
                        let entries = session::remove(&mut list, &gone);
                        let (out, kept) = each.drain(..).partition(|x| entries.iter().any(|e| has(&e.url, &x.0)));
                        each = kept;
                        let into = Removed::default();
                        db.apply(&Change::Remove { gone, into: into.clone() }).unwrap();
                        let took = into.0.lock().unwrap().iter().map(|p| entry(&p.url, &p.title, p.visits as u32, p.last as u64)).collect();
                        assert_eq!(sorted(took), sorted(entries.clone()), "round {round}, step {step}: what was removed");
                        undo = Some((entries, out, into));
                    }
                    _ => {
                        if let Some((entries, out, removed)) = undo.take() {
                            session::restore_entries(&mut list, entries);
                            each.extend(out);
                            db.apply(&Change::PutBack(removed)).unwrap();
                        }
                    }
                }
                assert_eq!(sorted(db.pages(1000).unwrap()), sorted(list.clone()), "round {round}, step {step} ({what})");
                let mut want: Vec<_> = each.iter().map(|(u, at, jar)| (page_key(u).to_string(), *at as i64, jar.map(|j| j as i64))).collect();
                let mut got = vec![];
                for (id, url, at, jar) in visits(&db) {
                    let key = page_key(&url).to_string();
                    assert_eq!(*named.entry(id).or_insert(key.clone()), key, "round {round}, step {step}: id {id} names two pages");
                    got.push((key, at, jar));
                }
                want.sort();
                got.sort();
                assert_eq!(got, want, "round {round}, step {step} ({what}): the visits");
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
        db.apply(&Change::Remove { gone: Gone::ALL, into: Removed::default() }).unwrap();
        assert!(!holds(&d, "secret"), "cleared: no address and no title is left");
        for d in [d, killed] {
            std::fs::remove_dir_all(d).unwrap();
        }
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
        s.forget_history(private, "https://a.example/");
        let Link::Here(db) = &s.history_store.link else { panic!("tests have a database in memory") };
        let got: Vec<_> = visits(&db.borrow()).into_iter().map(|(_, url, _, jar)| (url, jar)).collect();
        assert_ne!(jar, 0);
        assert_eq!(got, [("https://a.example/".to_string(), Some(0)), ("https://a.example/".to_string(), Some(jar))]);
        assert!(s.check_history().is_empty() && s.history[0].title.is_empty(), "{:?}", s.history);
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
        s.take_history(Gone { urls: vec![], range: Some(newest(10)) });
        assert_eq!(s.history.len(), HISTORY_CAP - 10);
        s.take_history(Gone::pages(vec!["https://95.example".into()]));
        assert!(poll(&mut s) && !poll(&mut s), "once");
        assert_eq!((s.history.len(), s.history[0].last), (HISTORY_CAP, T + 89));
        assert!(s.history.is_sorted_by_key(|h| h.last) && !s.history.iter().any(|h| h.url == "https://95.example"));
        s.take_history(Gone::ALL);
        poll(&mut s);
        assert!(s.history.is_empty() && s.history_store.pages().is_empty(), "everything means the older ones too");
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
