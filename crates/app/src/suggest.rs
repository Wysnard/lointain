//! Off-thread search suggestions with debounce and in-flight cancellation.
//!
//! One background thread handles all requests sequentially, so at most one HTTP request is ever
//! in flight. Every keystroke bumps a shared generation counter: pending debounces reset, and
//! any response whose generation is no longer current is dropped before it wakes the UI.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use lointain_core::suggest::{self, MAX_SUGGESTIONS};

use crate::state::{BarMode, State};

/// Wait after the last keystroke before sending a suggest request.
pub const DEBOUNCE: Duration = Duration::from_millis(150);

/// Timeout for one suggest HTTP request (short so a slow network never stalls later typing).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

enum Job {
    Query { seq: u64, url: String, query: String },
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub seq: u64,
    pub query: String,
    pub items: Vec<String>,
}

/// A background worker that debounces queries and fetches search suggestions off the UI thread.
pub struct Suggester {
    tx: mpsc::Sender<Job>,
    rx: mpsc::Receiver<Reply>,
    latest: Arc<AtomicU64>,
}

impl Suggester {
    /// Starts the live suggest worker backed by `ureq` (no cookies, 2s global timeout).
    pub fn new(wake: impl Fn() + Send + 'static) -> Suggester {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(REQUEST_TIMEOUT))
            .build()
            .into();
        Suggester::with_fetcher(DEBOUNCE, wake, move |url, query| fetch_live(&agent, url, query))
    }

    /// Starts a worker with a custom debounce and fetcher (used by tests with a fake fetcher).
    pub fn with_fetcher(
        debounce: Duration,
        wake: impl Fn() + Send + 'static,
        fetcher: impl Fn(&str, &str) -> Vec<String> + Send + 'static,
    ) -> Suggester {
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (rep_tx, rep_rx) = mpsc::channel::<Reply>();
        let latest = Arc::new(AtomicU64::new(0));
        let worker_latest = Arc::clone(&latest);
        std::thread::Builder::new()
            .name("lointain-suggest".into())
            .spawn(move || worker_loop(job_rx, rep_tx, worker_latest, debounce, wake, fetcher))
            .expect("suggest thread");
        Suggester { tx: job_tx, rx: rep_rx, latest }
    }

    /// Queues a debounced suggest fetch, invalidating any previous or in-flight request.
    pub fn request(&self, url: String, query: String) -> u64 {
        let seq = self.latest.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.tx.send(Job::Query { seq, url, query });
        seq
    }

    /// Cancels any pending debounce and invalidates any in-flight request.
    pub fn cancel(&self) -> u64 {
        let seq = self.latest.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.tx.send(Job::Cancel);
        seq
    }

    /// Cheap, non-blocking check for the newest reply (returns `None` immediately when empty).
    pub fn try_recv(&self) -> Option<Reply> {
        let mut out = None;
        while let Ok(r) = self.rx.try_recv() {
            out = Some(r);
        }
        out
    }
}

fn fetch_live(agent: &ureq::Agent, url: &str, query: &str) -> Vec<String> {
    let Ok(mut resp) = agent.get(url).header("Accept", "application/json").call() else {
        return vec![];
    };
    let Ok(body) = resp.body_mut().read_to_string() else {
        return vec![];
    };
    suggest::parse_opensearch(&body, query, MAX_SUGGESTIONS)
}

fn worker_loop(
    rx: mpsc::Receiver<Job>,
    tx: mpsc::Sender<Reply>,
    latest: Arc<AtomicU64>,
    debounce: Duration,
    wake: impl Fn(),
    fetcher: impl Fn(&str, &str) -> Vec<String>,
) {
    let mut pending: Option<(u64, String, String, Instant)> = None;
    loop {
        let next = match &pending {
            None => match rx.recv() {
                Ok(job) => Some(job),
                Err(_) => return,
            },
            Some((_, _, _, deadline)) => {
                let now = Instant::now();
                if now >= *deadline {
                    None
                } else {
                    match rx.recv_timeout(*deadline - now) {
                        Ok(job) => Some(job),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        };
        if let Some(job) = next {
            match job {
                Job::Query { seq, url, query } => {
                    pending = Some((seq, url, query, Instant::now() + debounce));
                }
                Job::Cancel => {
                    pending = None;
                }
            }
            continue;
        }
        let Some((seq, url, query, _)) = pending.take() else { continue };
        // A newer keystroke arrived right at the debounce edge: skip the network call.
        if latest.load(Ordering::Acquire) != seq {
            continue;
        }
        let items = fetcher(&url, &query);
        // Drop the result if any keystroke or cancel happened while the request was in flight.
        if latest.load(Ordering::Acquire) != seq {
            continue;
        }
        if tx.send(Reply { seq, query, items }).is_err() {
            return;
        }
        wake();
    }
}

/// Syncs the background suggester with the command bar's current query, mode and privacy state.
/// Clears stale suggestions and cancels in-flight requests whenever the query changes, becomes
/// an address, empties, or enters private browsing.
pub fn sync(s: &mut State) {
    let eligible = s.bar.open
        && s.bar.scope.is_none()
        && matches!(s.bar.mode, BarMode::NewTab | BarMode::Edit | BarMode::NewSplit)
        && s.inline_completion().is_none();
    // Gate cheaply on suggest::request first so empty inputs, URLs, and private browsing never
    // run `s.results()` on every keystroke; only skip Commands when a live request would fire.
    let wanted = if eligible
        && let Some(req) = suggest::request(&s.bar.query.text, s.b.in_private(), s.config().search.suggest_template())
    {
        if s.suggester.is_some()
            && s.results().first().is_some_and(|r| r.kind == lointain_core::commands::Kind::Command)
        {
            None
        } else {
            Some(req)
        }
    } else {
        None
    };
    let key = wanted.as_ref().map(|(url, _)| url.as_str());
    if s.bar.suggest_url.as_deref() == key {
        return;
    }
    s.bar.suggestions.clear();
    match wanted {
        Some((url, query)) => {
            s.bar.suggest_url = Some(url.clone());
            if let Some(sug) = &s.suggester {
                s.bar.suggest_gen = sug.request(url, query);
            } else {
                s.bar.suggest_gen = s.bar.suggest_gen.wrapping_add(1);
            }
        }
        None => {
            s.bar.suggest_url = None;
            if let Some(sug) = &s.suggester {
                s.bar.suggest_gen = sug.cancel();
            } else {
                s.bar.suggest_gen = s.bar.suggest_gen.wrapping_add(1);
            }
        }
    }
}

/// Cancels any pending or in-flight suggest work and clears shown suggestion rows.
pub fn clear(s: &mut State) {
    if s.bar.suggestions.is_empty() && s.bar.suggest_url.is_none() {
        return;
    }
    s.bar.suggestions.clear();
    s.bar.suggest_url = None;
    if let Some(sug) = &s.suggester {
        s.bar.suggest_gen = sug.cancel();
    } else {
        s.bar.suggest_gen = s.bar.suggest_gen.wrapping_add(1);
    }
}

/// Cheaply picks up any completed suggestion reply on the UI frame loop. Returns `true` only
/// when the rows on screen actually changed, and preserves the user's current selection so
/// arriving suggestions never change what Enter does.
pub fn poll(s: &mut State) -> bool {
    let Some(reply) = s.suggester.as_ref().and_then(Suggester::try_recv) else {
        return false;
    };
    if !s.bar.open || s.b.in_private() || reply.seq != s.bar.suggest_gen {
        return false;
    }
    if s.bar.query.text.trim() != reply.query {
        return false;
    }
    if s.bar.suggestions == reply.items {
        return false;
    }
    // Preserve what Enter would pick if the user already moved selection down before suggestions landed.
    let selected_target = if s.bar.sel > 0 {
        s.results().get(s.bar.sel).map(|it| it.target.clone())
    } else {
        None
    };
    s.bar.suggestions = reply.items;
    if let Some(target) = selected_target {
        let items = s.results();
        if let Some(idx) = items.iter().position(|it| it.target == target) {
            s.bar.sel = idx;
        } else {
            // The selected row was pushed past the 9-row cap: trim suggestions so the user's
            // highlighted choice stays on screen and Enter still runs it.
            while !s.bar.suggestions.is_empty() {
                s.bar.suggestions.pop();
                if let Some(idx) = s.results().iter().position(|it| it.target == target) {
                    s.bar.sel = idx;
                    break;
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Barrier, Mutex};
    use std::sync::atomic::AtomicUsize;

    fn wait_for<T>(timeout: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if let Some(v) = f() {
                return Some(v);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn debounces_rapid_keystrokes_into_one_fetch() {
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_w = Arc::clone(&seen);
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_w = Arc::clone(&wakes);
        let sug = Suggester::with_fetcher(
            Duration::from_millis(50),
            move || {
                wakes_w.fetch_add(1, Ordering::Relaxed);
            },
            move |_url, q| {
                seen_w.lock().unwrap().push(q.to_string());
                vec![format!("{q} trait"), format!("{q} await")]
            },
        );

        let mut last_gen = 0;
        for q in ["r", "ru", "rus", "rust", "rust a", "rust async"] {
            last_gen = sug.request(format!("https://fake/?q={q}"), q.into());
            std::thread::sleep(Duration::from_millis(5));
        }

        let rep = wait_for(Duration::from_secs(2), || sug.try_recv()).expect("debounced reply arrives");
        assert_eq!(rep.seq, last_gen);
        assert_eq!(rep.query, "rust async");
        assert_eq!(rep.items, vec!["rust async trait", "rust async await"]);
        assert_eq!(*seen.lock().unwrap(), vec!["rust async"], "intermediate keystrokes were debounced away");
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn keystroke_during_in_flight_request_drops_its_result_and_keeps_at_most_one_in_flight() {
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let started_first = Arc::new(Barrier::new(2));
        let release_first = Arc::new(Barrier::new(2));

        let in_flight_w = Arc::clone(&in_flight);
        let max_w = Arc::clone(&max_in_flight);
        let started_w = Arc::clone(&started_first);
        let release_w = Arc::clone(&release_first);

        let sug = Suggester::with_fetcher(
            Duration::from_millis(15),
            || {},
            move |_url, q| {
                let cur = in_flight_w.fetch_add(1, Ordering::SeqCst) + 1;
                max_w.fetch_max(cur, Ordering::SeqCst);
                if q == "rust" {
                    started_w.wait();
                    release_w.wait();
                }
                in_flight_w.fetch_sub(1, Ordering::SeqCst);
                vec![format!("{q} suggestion")]
            },
        );

        let gen1 = sug.request("https://fake/?q=rust".into(), "rust".into());
        // Wait until the first request is genuinely in flight inside the fetcher.
        started_first.wait();
        // Type another keystroke while `rust` is still in flight.
        let gen2 = sug.request("https://fake/?q=rust+async".into(), "rust async".into());
        assert!(gen2 > gen1);
        // Let the first request finish now.
        release_first.wait();

        let rep = wait_for(Duration::from_secs(2), || sug.try_recv()).expect("second reply arrives");
        assert_eq!(rep.seq, gen2, "stale in-flight reply for gen1 must be dropped");
        assert_eq!(rep.query, "rust async");
        assert_eq!(rep.items, vec!["rust async suggestion"]);
        assert_eq!(max_in_flight.load(Ordering::SeqCst), 1, "at most one request ever in flight");
    }

    #[test]
    fn cancel_prevents_fetch_and_private_or_url_never_fetches() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_w = Arc::clone(&calls);
        let sug = Suggester::with_fetcher(
            Duration::from_millis(40),
            || {},
            move |_url, _q| {
                calls_w.fetch_add(1, Ordering::SeqCst);
                vec!["never".into()]
            },
        );

        let mut s = State::demo();
        s.suggester = Some(sug);
        s.bar.open = true;

        // Typing then cancelling before debounce fires makes zero fetches.
        s.bar.query = rune::TextEdit::new("rust async");
        sync(&mut s);
        clear(&mut s);

        // Typing a URL makes zero fetches.
        s.bar.query = rune::TextEdit::new("github.com");
        sync(&mut s);

        // Typing in private browsing makes zero fetches.
        s.b.open_private("Private");
        s.bar.query = rune::TextEdit::new("secret query");
        sync(&mut s);

        // Wait past the debounce window and verify the fetcher was never invoked.
        std::thread::sleep(Duration::from_millis(90));
        assert_eq!(calls.load(Ordering::SeqCst), 0, "cancelled, URL, and private queries must never hit the network");
        assert!(!poll(&mut s), "idle poll reports no change");
    }

    #[test]
    fn arriving_suggestions_never_replace_top_row_or_change_enter() {
        let sug = Suggester::with_fetcher(Duration::from_millis(10), || {}, |_url, q| {
            vec![format!("{q} trait"), format!("{q} await"), format!("{q} book")]
        });
        let mut s = State::demo();
        s.suggester = Some(sug);
        s.bar.open = true;
        // Single word matching Search "wik" (row 0), tab "Lointain — Wikipedia" (row 1),
        // and history "Arc (web browser) - Wikipedia" (row 2).
        s.bar.query = rune::TextEdit::new("wik");
        sync(&mut s);

        let before = s.results();
        let top_before = before[0].target.clone();
        assert_eq!(before[0].kind, lointain_core::commands::Kind::Search);
        assert_eq!(before[1].kind, lointain_core::commands::Kind::Tab);
        // Simulate the user pressing Down once to select the tab row BEFORE suggestions arrive.
        let picked_before = before[1].target.clone();
        s.bar.sel = 1;

        assert!(wait_for(Duration::from_secs(2), || poll(&mut s).then_some(())).is_some(), "suggestions arrived");
        let after = s.results();
        assert_eq!(after[0].target, top_before, "top row never replaced");
        assert_eq!(after[0].title, "wik", "search row stays first");
        assert_eq!(after[1].title, "wik trait", "suggestions appear under the search row");
        assert_eq!(after[s.bar.sel].target, picked_before, "Enter still picks the row the user selected");
        // A second poll with no new reply asks for no redraw.
        assert!(!poll(&mut s));
    }
}
