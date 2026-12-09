//! When Chromium's browser-thread work runs. Pure logic, no CEF, so it is unit-tested.
//!
//! With `external_message_pump`, Chromium asks (from any thread) for its work to run after
//! `delay_ms` (`on_schedule_message_pump_work`), and the app must call `do_message_loop_work` on
//! the main thread by then. Input routing, the browser compositor's frames and every timer of
//! the browser process wait for that call: one that comes late is a dropped frame while
//! scrolling or a video frame shown late.
//!
//! The rules (CEF's own `MainMessageLoopExternalPump` keeps the same ones):
//! - A request for sooner replaces a pending later one. The old code dropped any request made
//!   while a timer was pending, so a 4 ms ask behind a 33 ms timer waited 33 ms.
//! - "Now" requests coalesce: one main-queue dispatch stands for all of them until it runs. The
//!   old code dispatched one per request, hundreds per frame on a busy page, each a pump call.
//! - A delay is capped at [`MAX_DELAY_MS`], so a forgotten timer is never late by more.

/// The longest Chromium waits for its work, whatever it asked (CEF's sample uses the same).
pub const MAX_DELAY_MS: i64 = 1000 / 30;

/// What the caller must do after a request: nothing, dispatch a pump on the main queue now, or
/// after this many milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispatch {
    None,
    Now,
    After(i64),
}

/// The pending wake-ups. Times are in nanoseconds on any monotonic clock the caller picks.
#[derive(Clone, Debug, Default)]
pub struct Scheduler {
    /// A "now" dispatch is on the main queue and has not run yet.
    now_pending: bool,
    /// The earliest timer deadline on the main queue that has not run yet.
    timer_at: Option<u64>,
}

impl Scheduler {
    pub const fn new() -> Self {
        Scheduler { now_pending: false, timer_at: None }
    }

    /// Chromium asks for its work within `delay_ms` (negative means now) at time `now`.
    pub fn request(&mut self, now: u64, delay_ms: i64) -> Dispatch {
        let delay = delay_ms.clamp(0, MAX_DELAY_MS);
        if delay == 0 {
            if self.now_pending {
                return Dispatch::None;
            }
            self.now_pending = true;
            return Dispatch::Now;
        }
        let at = now + delay as u64 * 1_000_000;
        // A pending "now" or an earlier timer already covers this deadline.
        if self.now_pending || self.timer_at.is_some_and(|t| t <= at) {
            return Dispatch::None;
        }
        self.timer_at = Some(at);
        Dispatch::After(delay)
    }

    /// The "now" dispatch runs: pump. Every pending timer is covered by this pump too, since
    /// Chromium asks again for whatever work is still ahead after it.
    pub fn on_now(&mut self) -> bool {
        self.now_pending = false;
        self.timer_at = None;
        true
    }

    /// A timer dispatched for deadline-in-`delay` fires at `now`. True when it must pump: it is
    /// the pending deadline (or a later one superseded by nothing), not a stale timer whose
    /// work an earlier pump already did.
    pub fn on_timer(&mut self, now: u64) -> bool {
        match self.timer_at {
            // libdispatch may fire a hair early; 1 ms of slack keeps the deadline's pump.
            Some(at) if now + 1_000_000 >= at => {
                self.timer_at = None;
                true
            }
            _ => false,
        }
    }

    /// Any pump ran (the heartbeat, a direct call): the work up to now is done.
    pub fn on_pumped(&mut self, now: u64) {
        if self.timer_at.is_some_and(|t| t <= now + 1_000_000) {
            self.timer_at = None;
        }
    }
}

/// How late the pumps ran against what Chromium asked: a live measure, logged at quit and read
/// by the perf audit.
#[derive(Clone, Debug, Default)]
pub struct Lateness {
    /// Lateness samples in microseconds (bounded: the oldest are dropped past 65,536).
    samples: Vec<u32>,
    pub pumps: u64,
    pub requests: u64,
    /// Pumps whose work took 8 ms or more, and the longest one, in microseconds.
    pub long_work: u64,
    pub max_work_us: u64,
    pub work_us: u64,
}

impl Lateness {
    pub const fn new() -> Self {
        Lateness { samples: Vec::new(), pumps: 0, requests: 0, long_work: 0, max_work_us: 0, work_us: 0 }
    }

    pub fn record(&mut self, late_us: u64) {
        if self.samples.len() >= 65_536 {
            self.samples.drain(..32_768);
        }
        self.samples.push(late_us.min(u32::MAX as u64) as u32);
    }

    /// One pump's work took `us` microseconds.
    pub fn took(&mut self, us: u64) {
        self.work_us += us;
        self.max_work_us = self.max_work_us.max(us);
        if us >= 8_000 {
            self.long_work += 1;
        }
    }

    pub fn work_line(&self) -> String {
        format!("work_ms={:.0} work_long8={} work_max_ms={:.1}", self.work_us as f64 / 1000.0, self.long_work, self.max_work_us as f64 / 1000.0)
    }

    /// (p50, p99, max) lateness in microseconds, or None with no samples.
    pub fn summary(&self) -> Option<(u32, u32, u32)> {
        if self.samples.is_empty() {
            return None;
        }
        let mut s = self.samples.clone();
        s.sort_unstable();
        let at = |q: f64| s[((s.len() - 1) as f64 * q).round() as usize];
        Some((at(0.5), at(0.99), *s.last().unwrap()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn a_sooner_request_replaces_a_later_timer() {
        let mut s = Scheduler::new();
        assert_eq!(s.request(0, 30), Dispatch::After(30));
        assert_eq!(s.request(0, 4), Dispatch::After(4), "a 4 ms ask behind a 30 ms timer must get its own timer");
        assert!(s.on_timer(4 * MS), "the 4 ms timer pumps");
        assert!(!s.on_timer(30 * MS), "the stale 30 ms timer does nothing: its work ran at 4 ms");
    }

    #[test]
    fn a_later_request_rides_on_an_earlier_timer() {
        let mut s = Scheduler::new();
        assert_eq!(s.request(0, 5), Dispatch::After(5));
        assert_eq!(s.request(1 * MS, 20), Dispatch::None);
    }

    #[test]
    fn now_requests_coalesce_until_the_pump_runs() {
        let mut s = Scheduler::new();
        assert_eq!(s.request(0, 0), Dispatch::Now);
        for _ in 0..100 {
            assert_eq!(s.request(0, 0), Dispatch::None);
        }
        assert_eq!(s.request(0, 10), Dispatch::None, "a pending pump covers a later deadline");
        assert!(s.on_now());
        assert_eq!(s.request(0, 0), Dispatch::Now, "after the pump, the next ask dispatches again");
    }

    #[test]
    fn delays_are_capped() {
        let mut s = Scheduler::new();
        assert_eq!(s.request(0, 10_000), Dispatch::After(MAX_DELAY_MS));
        let mut s = Scheduler::new();
        assert_eq!(s.request(0, -5), Dispatch::Now);
    }

    /// Liveness: whatever the order of asks, each is served by a pump no later than its
    /// (capped) deadline, assuming the main queue runs dispatches on time.
    #[test]
    fn every_ask_is_served_by_its_deadline() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for _round in 0..200 {
            let mut s = Scheduler::new();
            // The main queue: (fire time, is a timer).
            let mut queue: Vec<(u64, bool)> = vec![];
            let mut open: Vec<u64> = vec![]; // deadlines asked and not yet served
            let mut now = 0u64;
            for _ in 0..300 {
                now += rnd(3 * MS);
                // Run what is due, in time order.
                queue.sort_by_key(|q| q.0);
                while let Some(&(t, timer)) = queue.first() {
                    if t > now {
                        break;
                    }
                    queue.remove(0);
                    let pumped = if timer { s.on_timer(t) } else { s.on_now() };
                    if pumped {
                        for d in &open {
                            assert!(t <= *d + MS, "a pump at {t} served an ask due at {d}: late");
                        }
                        open.clear();
                    }
                }
                // Nothing asked may stay unserved past its deadline.
                for d in &open {
                    assert!(*d + MS >= now, "an ask due at {d} is still unserved at {now}");
                }
                let delay = match rnd(4) {
                    0 => 0,
                    1 => rnd(5) as i64,
                    2 => rnd(40) as i64,
                    _ => rnd(200) as i64,
                };
                open.push(now + delay.clamp(0, MAX_DELAY_MS) as u64 * MS);
                match s.request(now, delay) {
                    Dispatch::Now => queue.push((now, false)),
                    Dispatch::After(ms) => queue.push((now + ms as u64 * MS, true)),
                    Dispatch::None => {}
                }
            }
            // Run out the queue: every ask left is served, on time.
            queue.sort_by_key(|q| q.0);
            for (t, timer) in queue {
                let pumped = if timer { s.on_timer(t) } else { s.on_now() };
                if pumped {
                    for d in &open {
                        assert!(t <= *d + MS, "a pump at {t} served an ask due at {d}: late");
                    }
                    open.clear();
                }
            }
            assert!(open.is_empty(), "asks never served: {open:?}");
        }
    }

    #[test]
    fn lateness_summary() {
        let mut l = Lateness::new();
        assert_eq!(l.summary(), None);
        for v in 1..=100 {
            l.record(v);
        }
        let (p50, p99, max) = l.summary().unwrap();
        assert!((50..=51).contains(&p50));
        assert_eq!(p99, 99);
        assert_eq!(max, 100);
    }
}
