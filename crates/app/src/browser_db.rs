//! Another browser's SQLite database (Chromium's `History`, Firefox's `places.sqlite`, Safari's
//! `History.db`), read from a private copy: the browser may be open and holding locks, and
//! nothing may be written beside its files. Call off the UI thread.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use lointain_core::import::{FirefoxBookmark, ImportedHistory, is_importable_url};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Row};

/// How often to copy again when the browser writes during the copy, and the pause between.
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(50);

const DIR_PREFIX: &str = "lointain-import-";
/// A copy lives for seconds; one this old was left by a Lointain that quit or died during it.
const ABANDONED: Duration = Duration::from_secs(60 * 60);

/// A copy of the database, deleted when dropped.
pub struct BrowserDb {
    // Before the folder: fields drop in this order, so SQLite closes its files first.
    conn: Connection,
    _dir: CopyDir,
}

impl BrowserDb {
    pub fn open(db: &Path) -> Result<BrowserDb, String> {
        let (dir, copy) = copy(db)?;
        // Writable, though only read: SQLite has to replay the log, or roll back a half-written
        // change, in the copy.
        let conn = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(|e| e.to_string())?;
        Ok(BrowserDb { conn, _dir: dir })
    }

    /// Web pages from a query for address, title, visits and last visit (Unix seconds).
    pub fn history(&self, sql: &str) -> Result<Vec<ImportedHistory>, String> {
        self.rows(sql, |r| {
            Ok(ImportedHistory {
                url: words(r, 0)?,
                title: words(r, 1)?,
                visits: number(r, 2)?.and_then(|n| u32::try_from(n).ok()).unwrap_or(1).max(1),
                last: number(r, 3)?.and_then(|n| u64::try_from(n).ok()).unwrap_or(1),
            })
        })
        .map(|mut rows| {
            rows.retain(|h| is_importable_url(&h.url));
            rows
        })
    }

    /// The bookmarks and folders of Firefox's `places.sqlite`, in the order Firefox shows them.
    pub fn firefox_bookmarks(&self) -> Result<Vec<FirefoxBookmark>, String> {
        let sql = "SELECT b.id, b.parent, b.type, coalesce(b.title, p.title), p.url FROM moz_bookmarks b LEFT JOIN moz_places p ON b.fk = p.id LEFT JOIN moz_bookmarks parent ON b.parent = parent.id WHERE b.type IN (1, 2) ORDER BY coalesce(parent.position, 0), b.parent, b.position;";
        self.rows(sql, |r| {
            Ok(FirefoxBookmark {
                id: number(r, 0)?.unwrap_or(0),
                parent: number(r, 1)?.unwrap_or(0),
                folder: number(r, 2)? == Some(2),
                title: words(r, 3)?,
                url: words(r, 4)?,
            })
        })
    }

    fn rows<T>(&self, sql: &str, row: impl FnMut(&Row) -> rusqlite::Result<T>) -> Result<Vec<T>, String> {
        let read = || self.conn.prepare(sql)?.query_map([], row)?.collect::<rusqlite::Result<Vec<T>>>();
        read().map_err(|e| e.to_string())
    }
}

/// A column's text on one line. Another program wrote it, so it may be missing or not UTF-8.
fn words(r: &Row, i: usize) -> rusqlite::Result<String> {
    Ok(match r.get_ref(i)? {
        ValueRef::Text(t) => String::from_utf8_lossy(t).replace(char::is_control, " ").trim().to_string(),
        _ => String::new(),
    })
}

fn number(r: &Row, i: usize) -> rusqlite::Result<Option<i64>> {
    Ok(match r.get_ref(i)? {
        ValueRef::Integer(n) => Some(n),
        ValueRef::Real(f) if f.is_finite() => Some(f as i64),
        _ => None,
    })
}

/// Copies the database with what belongs to it: `-wal` holds the newest changes, `-journal` how to
/// undo a change that is half written. (`-shm` is only an index of the log; SQLite makes it anew.)
///
/// The copy is whole when neither the main file nor its `-wal` changed meanwhile.
fn copy(db: &Path) -> Result<(CopyDir, PathBuf), String> {
    let wal = beside(db, "-wal");
    let meta = |p: &Path| std::fs::metadata(p).and_then(|m| Ok((m.len(), m.modified()?)));
    let stamp = || {
        let main = meta(db).map_err(|e| e.to_string())?;
        let wal_meta = match meta(&wal) {
            Ok(m) => Some(m),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        Ok::<_, String>((main, wal_meta))
    };
    let make_writable = |p: &Path| std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string());
    for attempt in 0..TRIES {
        if attempt > 0 {
            std::thread::sleep(PAUSE);
        }
        let before = stamp()?;
        let dir = CopyDir::new().map_err(|e| e.to_string())?;
        let to = dir.0.join("copy.sqlite");
        std::fs::copy(db, &to).map_err(|e| e.to_string())?;
        make_writable(&to)?;
        for part in ["-wal", "-journal"] {
            let dst = beside(&to, part);
            match std::fs::copy(beside(db, part), &dst) {
                Ok(_) => make_writable(&dst)?,
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.to_string()),
                _ => {}
            }
        }
        if stamp()? == before {
            return Ok((dir, to));
        }
    }
    Err("the browser is busy writing to it".into())
}

fn beside(db: &Path, part: &str) -> PathBuf {
    let mut name = OsString::from(db);
    name.push(part);
    name.into()
}

/// A folder only this user can read, gone when dropped.
struct CopyDir(PathBuf);

impl CopyDir {
    fn new() -> std::io::Result<CopyDir> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{DIR_PREFIX}{}-{nanos}-{n}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Ok(CopyDir(dir))
    }
}

impl Drop for CopyDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Removes copies whose Lointain quit or died before it could.
pub fn sweep_leftovers(tmp: &Path) {
    for entry in std::fs::read_dir(tmp).into_iter().flatten().flatten() {
        let path = entry.path();
        let old_dir = std::fs::symlink_metadata(&path)
            .ok()
            .filter(|m| m.file_type().is_dir())
            .and_then(|m| m.modified().ok())
            .is_some_and(|t| t.elapsed().is_ok_and(|age| age > ABANDONED));
        if entry.file_name().to_string_lossy().starts_with(DIR_PREFIX) && old_dir {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &str = "SELECT url, title, visits, last FROM page ORDER BY rowid";

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lointain-browser-db-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Chromium keeps a rollback journal: during a change the main file is half new, and only the
    /// journal says what was there.
    #[test]
    fn a_change_the_browser_has_not_finished_is_left_out() {
        let dir = folder("journal");
        let db = dir.join("History");
        let browser = Connection::open(&db).unwrap();
        browser
            .execute_batch(
                "PRAGMA journal_mode = TRUNCATE; PRAGMA cache_size = 1; CREATE TABLE page(url, title, visits, last);
                 WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 500)
                 INSERT INTO page SELECT 'https://a.example/' || i, 'before', 2, 5 FROM n;",
            )
            .unwrap();
        let settled = std::fs::read(&db).unwrap();
        browser.execute_batch("BEGIN; UPDATE page SET title = 'midway';").unwrap();
        assert_ne!(std::fs::read(&db).unwrap(), settled, "part of the change is in the main file already");

        let pages = BrowserDb::open(&db).unwrap().history(ALL).unwrap();
        assert_eq!(pages.len(), 500);
        assert!(pages.iter().all(|p| p.title == "before"));
        drop(browser);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn values_another_program_wrote_oddly_do_not_lose_the_rest() {
        let dir = folder("odd");
        let db = dir.join("History");
        Connection::open(&db)
            .unwrap()
            .execute_batch(
                "CREATE TABLE page(url, title, visits, last);
                 INSERT INTO page VALUES ('https://a.example/', 'one' || char(9) || 'two' || char(10) || 'three', 0, -11644473600),
                    ('https://b.example/', NULL, NULL, NULL), ('https://c.example/', CAST(x'41ff' AS TEXT), 3, 9), ('about:blank', 'no', 1, 1);",
            )
            .unwrap();
        let page = |url: &str, title: &str, visits, last| ImportedHistory { url: url.into(), title: title.into(), visits, last };
        assert_eq!(
            BrowserDb::open(&db).unwrap().history(ALL).unwrap(),
            [page("https://a.example/", "one two three", 1, 1), page("https://b.example/", "", 1, 1), page("https://c.example/", "A\u{fffd}", 3, 9)]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_copy_is_private_and_goes_when_done_or_when_its_lointain_died() {
        use std::os::unix::fs::PermissionsExt;
        let dir = folder("clean");
        let db = dir.join("History");
        Connection::open(&db).unwrap().execute_batch("CREATE TABLE page(url, title, visits, last);").unwrap();
        let open = BrowserDb::open(&db).unwrap();
        let copy = open._dir.0.clone();
        assert_eq!(std::fs::metadata(&copy).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(open.history("SELECT nothing FROM nowhere").is_err());
        drop(open);
        assert!(!copy.exists());

        let (old, new) = (dir.join(format!("{DIR_PREFIX}old")), dir.join(format!("{DIR_PREFIX}new")));
        std::fs::create_dir(&old).unwrap();
        std::fs::create_dir(&new).unwrap();
        std::fs::File::open(&old).unwrap().set_modified(SystemTime::now() - ABANDONED * 2).unwrap();
        sweep_leftovers(&dir);
        assert!(!old.exists() && new.exists() && db.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
