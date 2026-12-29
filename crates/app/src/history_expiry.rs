//! When visits older than `[history] keep_days` leave the history: at start, then once a day while
//! the browser is open. What goes, and how, is `Change::Expire` in `history_store.rs`, on the
//! database's own thread.
//!
//! A changed setting counts from the next start, or a day later, never sooner, so a wrong choice
//! can be put right first; so does a `config.toml` that could not be read at start, once it can.
//!
//! Chromium keeps 90 days of its own copy. Below that, what is past its time goes from there too,
//! once a day, through `history_sweep.rs`.
//!
//! Off in tests and headless scenes unless they start it ([`HistoryExpiry::start`]): their pages
//! have fixed dates.

use std::time::Duration;

use lointain_core::history_sweep::Sweep;

use crate::history_store::{Answer, Expired, take};
use crate::state::State;

const DAY: u64 = 86_400;
/// How often the date is read, in seconds of the app clock. That clock stands still while the Mac
/// sleeps, so it cannot count a day itself.
const LOOK_EVERY: f64 = 3_600.0;
/// An Undo for removed history is on offer: look again after this.
const BUSY: f64 = 60.0;
/// Chromium forgets a visit by itself after this many days.
const CHROMIUM_KEEPS: u32 = 90;

/// When the history is next looked through.
#[derive(Default)]
pub struct HistoryExpiry {
    state: On,
    /// The app clock's time of the next look at the date.
    next: f64,
    /// When the last expiry was, or the setting's last change (unix seconds).
    since: u64,
    /// The setting as last seen.
    days: Option<u32>,
    under_way: Option<Answer<Expired>>,
}

#[derive(Default, PartialEq)]
enum On {
    #[default]
    Off,
    /// config.toml could not be read at start: nothing goes by a default the person may not want.
    Unread,
    On,
}

impl HistoryExpiry {
    /// For a browser starting with `days` in config.toml; `None` when that could not be read.
    pub fn start(days: Option<u32>) -> HistoryExpiry {
        HistoryExpiry { state: if days.is_some() { On::On } else { On::Unread }, days, ..Default::default() }
    }

    /// config.toml was read again, and is right.
    pub(crate) fn config_read(&mut self) {
        if self.state == On::Unread {
            self.state = On::On;
        }
    }
}

/// Starts an expiry when it is time, and takes what the last one did. Every frame: comparisons
/// only, but for one look at the date an hour. True when history went.
pub fn poll(s: &mut State, clock: f64, tx: &mut rune::Tx) -> bool {
    if s.history_expiry.state != On::On {
        return false;
    }
    let went = take(&mut s.history_expiry.under_way).is_some_and(|done| s.after_expiry(done));
    let days = s.config().history.keep_days;
    let changed = s.history_expiry.days != Some(days);
    if !changed && (days == 0 || clock < s.history_expiry.next) {
        return went;
    }
    let now = s.history_ui.fixed_clock.map_or_else(lointain_core::session::unix_now_secs, |(now, _)| now);
    let mut wait = LOOK_EVERY;
    if changed {
        (s.history_expiry.days, s.history_expiry.since) = (Some(days), now);
    } else if now.abs_diff(s.history_expiry.since) >= DAY {
        if s.history_undo_offered() {
            wait = BUSY;
        } else {
            s.history_expiry.since = now;
            s.history_expiry.under_way = Some(s.history_store.expire(now, days));
        }
    }
    s.history_expiry.next = clock + wait;
    if days > 0 {
        // A hair late, so the frame this wakes finds the time come.
        tx.wake_after(Duration::from_secs_f64(wait + 0.05));
    }
    went
}

impl State {
    fn after_expiry(&mut self, done: Expired) -> bool {
        if (1..CHROMIUM_KEEPS).contains(&done.days) {
            self.sweep_expired(Sweep::expired(done.cutoff));
        }
        if done.visits > 0 {
            eprintln!("lointain: {} visits older than {} days deleted from the history ([history] keep_days)", done.visits, done.days);
            self.schedule_icon_prune();
        }
        if done.went() {
            self.history_expired();
        }
        done.went()
    }
}
