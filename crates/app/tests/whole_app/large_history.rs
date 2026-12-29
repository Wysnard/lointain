//! The History tab over a history as large as years of browsing make it, on disk.

use lointain::history_store::HistoryStore;
use lointain::state::State;
use rune::{App, Env, Runtime};

fn redraws() -> u64 {
    lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws))
}

/// The processor time this thread has had, in milliseconds: its own work, without the time a busy
/// machine kept it waiting for its turn.
fn worked() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: a valid clock and a timespec to write to.
    assert_eq!(unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) }, 0);
    t.tv_sec as f64 * 1e3 + t.tv_nsec as f64 / 1e6
}

/// The History tab over 50,000 pages and 250,000 visits in a file: opening it, typing in its
/// search, sorting and scrolling never wait for the database, not even while another program
/// holds it up. Its rows come when they are read; then idle frames do nothing.
#[test]
fn a_large_history_never_holds_up_the_browser_ui() {
    const PAGES: i64 = 50_000;
    const VISITS: i64 = 250_000;
    let dir = std::env::temp_dir().join(format!("lointain-large-history-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    HistoryStore::open(&dir).close(std::time::Duration::from_secs(20));
    let other = rusqlite::Connection::open(dir.join("history.db")).unwrap();
    let now = lointain_core::session::unix_now_secs() as i64;
    // A year of visits; each page has five, a day or more apart. Four in a row are of one site.
    other
        .execute_batch(&format!(
            "PRAGMA synchronous = OFF; BEGIN;
             WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < {PAGES} - 1)
             INSERT INTO page (id, key, url, title, visits, last) SELECT i + 1, 'https://site' || (i / 4 % 900) || '.example/page/' || i, 'https://site' || (i / 4 % 900) || '.example/page/' || i, 'A page about ' || i, 5, {now} - i * 126 FROM n;
             WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < {VISITS} - 1)
             INSERT INTO visit (page, at, jar) SELECT i % {PAGES} + 1, {now} - i * 126, 0 FROM n;
             COMMIT;"
        ))
        .unwrap();
    let mut s = State::demo();
    s.use_history(HistoryStore::open(&dir));
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);

    // The thread stands still behind a write: whatever is asked of it waits, the UI does not.
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    rt.update(|s, _| s.open_tab("https://just-visited.example/"));
    let mut worst: (f64, String) = (0.0, String::new());
    let mut longest: (f64, String) = (0.0, String::new());
    let mut frame = |rt: &mut Runtime<State>, what: &str, step: &mut dyn FnMut(&mut Runtime<State>)| {
        let (at, before) = (std::time::Instant::now(), worked());
        step(rt);
        rt.frame(1.0 / 60.0);
        let (ms, took) = (worked() - before, at.elapsed().as_secs_f64() * 1000.0);
        if ms > worst.0 {
            worst = (ms, what.to_string());
        }
        if took > longest.0 {
            longest = (took, what.to_string());
        }
        ms
    };
    let opening = frame(&mut rt, "opening the tab", &mut |rt| rt.update(|s, _| { s.open_history(); }));
    for typed in ["p", "pa", "pag", "page"] {
        frame(&mut rt, "typing, nothing read yet", &mut |rt| rt.update(|s, _| s.history_ui.search = rune::TextEdit::new(typed)));
    }
    assert!(rt.state.history_ui.listing.shown.is_none(), "the database is held up: nothing above waited for it");
    rt.update(|s, _| s.history_ui.search = rune::TextEdit::new(""));
    other.execute_batch("COMMIT").unwrap();

    /// Runs frames until the list on screen answers `query` in full, and says how long it took.
    fn until(rt: &mut Runtime<State>, frame: &mut dyn FnMut(&mut Runtime<State>), there: &dyn Fn(&lointain::history::Shown) -> bool) -> f64 {
        let at = std::time::Instant::now();
        while !rt.state.history_ui.listing.shown.as_ref().is_some_and(there) {
            assert!(at.elapsed().as_secs() < 30, "the list never came");
            frame(rt);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        at.elapsed().as_secs_f64() * 1000.0
    }
    let first = until(&mut rt, &mut |rt| { frame(rt, "rows arriving", &mut |_| {}); }, &|sh| sh.query.search.is_empty());
    let shown = |rt: &Runtime<State>| rt.state.history_ui.listing.shown.as_ref().map(|sh| (sh.timeline.rows.len() as i64, sh.timeline.pages as i64, sh.rows.len())).unwrap();
    assert_eq!((shown(&rt).0, shown(&rt).1), (VISITS + 1, PAGES + 1), "every page on every day of it, and the one just visited");
    // Folds, a quarter as many as visits: one opens and closes, and Select opens them all.
    let folds = rt.state.history_ui.listing.shown.as_ref().unwrap().timeline.folds.clone();
    assert!(folds.len() as i64 > VISITS / 5, "{} folds", folds.len());
    let lines = |rt: &Runtime<State>| rt.state.history_ui.listing.shown.as_ref().unwrap().len();
    let closed = lines(&rt);
    let mut folding = 0.0_f64;
    for (what, more) in [("opening a fold", true), ("closing a fold", false)] {
        folding = folding.max(frame(&mut rt, what, &mut |rt| rt.update(|s, _| s.history_ui.toggle_fold(&folds[1].key))));
        assert_eq!(lines(&rt) > closed, more, "{what}");
    }
    for on in [true, false] {
        folding = folding.max(frame(&mut rt, "Select over folds", &mut |rt| rt.update(|s, _| s.history_ui.select_mode(on))));
        // Rows that come in from no height never fill the window: only those on screen may.
        let drawn = rt.elements().iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("history-row-"))).count();
        assert!(drawn < 150, "Select {on} drew {drawn} rows");
    }
    let mut idle = |rt: &mut Runtime<State>| { frame(rt, "rows arriving", &mut |_| {}); };
    // A word typed letter by letter: the last question's answer lands.
    for typed in ["s", "si", "sit", "site7", "site77", "site777."] {
        idle(&mut rt);
        rt.update(|s, _| s.history_ui.search = rune::TextEdit::new(typed));
    }
    let searched = until(&mut rt, &mut idle, &|sh| sh.query.search == "site777.");
    assert_eq!(shown(&rt).1, (0..PAGES).filter(|i| i / 4 % 900 == 777).count() as i64);
    rt.update(|s, _| {
        s.history_ui.search = rune::TextEdit::new("");
        s.history_ui.sort = lointain_core::history::HistorySort::AZ;
        s.history_ui.group = lointain_core::history::HistoryGroup::ByWebsite;
    });
    let sorted = until(&mut rt, &mut idle, &|sh| sh.query.sort == lointain_core::history::HistorySort::AZ);
    let (list, _) = rt.presented("history-list").unwrap();
    for _ in 0..120 {
        frame(&mut rt, "scrolling", &mut |rt| rt.wheel(list[0] + 200.0, list[1] + 200.0, -900.0));
    }
    // On a busy machine the frames above outrun the database: scroll on until its rows are there.
    let scrolling = std::time::Instant::now();
    while shown(&rt).2 <= 1000 && scrolling.elapsed().as_secs() < 30 {
        frame(&mut rt, "scrolling", &mut |rt| rt.wheel(list[0] + 200.0, list[1] + 200.0, -900.0));
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    eprintln!("large history: folding {folding:.1} ms, opening {opening:.1} ms, worst frame {:.1} ms ({}), longest {:.1} ms ({}); rows after {first:.0} ms, a search {searched:.0} ms, sorted by site {sorted:.0} ms; {} rows read", worst.0, worst.1, longest.0, longest.1, shown(&rt).2);
    assert!(shown(&rt).2 > 1000, "scrolling reads on");
    // About 15 ms of work in this debug build. A wait is no work, so it has a limit of its own, which
    // a busy machine stays under: the held-up database makes one of seconds (`LOCKED`).
    assert!(worst.0 < 100.0, "{} took {:.1} ms of the main thread", worst.1, worst.0);
    assert!(longest.0 < 1000.0, "{} held up the main thread for {:.1} ms", longest.1, longest.0);
    for _ in 0..100 {
        rt.frame(1.0 / 60.0);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let before = redraws();
    for _ in 0..240 {
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(redraws() - before, 0, "240 idle frames on a large history redrew");

    // The first expiry of a history nobody limited: eleven months of it go at once, and the page
    // opened meanwhile, the History tab and the frames wait for none of it.
    let before: i64 = other.query_row("SELECT count(*) FROM visit", [], |r| r.get(0)).unwrap();
    rt.update(|s, _| {
        let _ = s.set_setting("history.keep_days", lointain_core::config_edit::TomlValue::Int(30));
        s.history_expiry = lointain::history_expiry::HistoryExpiry::start(Some(30));
    });
    let at = std::time::Instant::now();
    let mut slowest: f64 = 0.0;
    let mut opened = false;
    let mut took = None;
    // The visits go first. The database then empties its log, however long the disk takes, and only
    // then tells the browser, which reads its list again: pages keep one of their five visits.
    let told = |rt: &Runtime<State>| rt.state.history.iter().all(|h| h.visits < 5);
    while took.is_none() || !told(&rt) {
        assert!(at.elapsed().as_secs() < 30, "the expiry never ended, or the browser never heard of it");
        let frame = std::time::Instant::now();
        if !std::mem::replace(&mut opened, true) {
            rt.frame(1.0 / 60.0);
            rt.update(|s, _| s.open_tab("https://meanwhile.example/"));
        }
        rt.frame(1.0 / 60.0);
        slowest = slowest.max(frame.elapsed().as_secs_f64() * 1000.0);
        std::thread::sleep(std::time::Duration::from_millis(1));
        if took.is_none() && other.query_row("SELECT min(at) FROM visit", [], |r| r.get::<_, i64>(0)).unwrap() > now - 31 * 86_400 {
            took = Some(at.elapsed());
        }
    }
    let left: i64 = other.query_row("SELECT count(*) FROM visit", [], |r| r.get(0)).unwrap();
    eprintln!("expiry: {} of {before} visits gone after {:.0} ms, slowest frame {slowest:.1} ms", before - left, took.unwrap().as_secs_f64() * 1000.0);
    assert!(before - left > 200_000 && left > 15_000, "{left} of {before} left");
    assert!(slowest < 100.0, "a frame took {slowest:.1} ms during the expiry");
    assert_eq!(rt.state.check_history(), Vec::<String>::new());
    std::fs::remove_dir_all(dir).unwrap();
}
