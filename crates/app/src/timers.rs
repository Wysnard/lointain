//! Frame-loop timers and deferred background maintenance sweeps.
//!
//! Keeps idle frames free of work: each check does a cheap presence or timestamp test and schedules
//! a bounded wake only when something is actively counting down.

use std::time::Duration;

use rune::Tx;

use crate::state::State;
use crate::{ext_mirror, history_expiry, history_store, history_sweep, shelf, wakes};

/// If no page has loaded several seconds after the first one started, Chromium is most likely
/// waiting on the macOS keychain, whose password prompt can open on another display or behind
/// a window. Say so once, instead of leaving a blank page.
pub(crate) fn keychain_hint(s: &mut State, tx: &mut Tx) -> bool {
    const WAIT: Duration = Duration::from_secs(8);
    let Some(at) = s.first_load else { return false };
    if !s.real_keychain || !s.nothing_loaded {
        return false;
    }
    if at.elapsed() < WAIT {
        tx.wake_after(WAIT - at.elapsed());
        return false;
    }
    s.first_load = None;
    let hint = lointain_core::toast::Toast::persistent_info(
        "Waiting on macOS Keychain: choose Always Allow (the prompt may be on another display)",
    )
    .with_source(lointain_core::toast::ToastSource::Keychain);
    s.push_toast(hint);
    eprintln!("lointain: no page loaded {}s after the first started: keychain prompt hint shown", WAIT.as_secs());
    true
}

/// Steps the frame-loop timers and deferred sweeps in their exact order: bar first-frame timing,
/// toast expiry, held-page reaping, shelf, history expiry/store/sweep, extension mirror, and
/// transient settings feedback.
pub(crate) fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if s.bar.open
        && s.bar.first_frame_ms.is_none()
        && let Some(t) = s.bar.opened_at
    {
        // The first frame after the key: what the person waits for.
        s.bar.first_frame_ms = Some(t.elapsed().as_secs_f64() * 1000.0);
        changed = true;
    }
    if s.toast.active().is_some() {
        if let Some(prev) = s.toast_last_clock.replace(clock) {
            let dt_ms = ((clock - prev).max(0.0) * 1000.0).round() as u64;
            if dt_ms > 0 && s.toast.tick(dt_ms) {
                s.toast_measured_size = None;
                changed = true;
            }
        }
        if let Some(wake_ms) = s.toast.next_wake_ms() {
            tx.wake_after(Duration::from_millis(wake_ms.max(16)));
        }
    } else {
        s.toast_last_clock = None;
    }
    let waiting = s.held.len();
    if let Some(secs) = s.reap_held(clock) {
        tx.wake_after(Duration::from_secs_f64(secs));
    }
    // An open shelf says what is kept: only then is a page going worth a redraw.
    changed |= waiting != s.held.len() && s.on_shelf();
    shelf::poll(s, clock, tx);
    changed |= history_expiry::poll(s, clock, tx);
    changed |= history_store::poll(s);
    history_sweep::poll(s);
    if let Some(wait) = history_sweep::wake_in(s) {
        tx.wake_after(wait);
    }
    ext_mirror::poll(s);
    if let Some(wait) = ext_mirror::wake_in(s) {
        tx.wake_after(wait);
    }
    if let Some(fb) = &s.settings.feedback
        && !fb.is_err
    {
        if fb.at.elapsed() > Duration::from_secs(3) {
            s.settings.feedback = None;
            changed = true;
        } else {
            tx.wake_after_key(wakes::SETTINGS_NOTE, Duration::from_millis(500));
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Feedback, FeedbackField};

    #[test]
    fn settings_feedback_clears_only_expired_non_error_notes() {
        let mut rt = rune::Runtime::new(State::demo(), crate::view::view, (700.0, 480.0), rune::Env::new(true, 1.0));
        // An expired error stays visible until the user corrects the field.
        rt.state.settings.feedback = Some(Feedback {
            field: FeedbackField::SearchUrl,
            msg: "Bad URL".into(),
            is_err: true,
            at: std::time::Instant::now() - Duration::from_secs(10),
        });
        let mut changed = false;
        rt.update(|s, tx| changed = poll(s, 1.0, tx));
        assert!(!changed);
        assert!(rt.state.settings.feedback.is_some(), "error feedback must not auto-clear");

        // An expired non-error note clears and reports a redraw.
        rt.state.settings.feedback = Some(Feedback {
            field: FeedbackField::SearchUrl,
            msg: "Saved".into(),
            is_err: false,
            at: std::time::Instant::now() - Duration::from_secs(10),
        });
        rt.update(|s, tx| changed = poll(s, 1.0, tx));
        assert!(changed);
        assert!(rt.state.settings.feedback.is_none(), "expired non-error note must clear");
    }

    #[test]
    fn keychain_hint_fires_only_when_real_keychain_and_nothing_loaded() {
        let mut rt = rune::Runtime::new(State::demo(), crate::view::view, (700.0, 480.0), rune::Env::new(true, 1.0));
        let old = std::time::Instant::now() - Duration::from_secs(15);
        rt.state.first_load = Some(old);
        rt.state.real_keychain = false;
        rt.state.nothing_loaded = true;
        let mut shown = false;
        rt.update(|s, tx| shown = keychain_hint(s, tx));
        assert!(!shown, "mock keychain must not show hint");

        rt.state.real_keychain = true;
        rt.state.nothing_loaded = false;
        rt.update(|s, tx| shown = keychain_hint(s, tx));
        assert!(!shown, "already-loaded session must not show hint");

        rt.state.nothing_loaded = true;
        rt.update(|s, tx| shown = keychain_hint(s, tx));
        assert!(shown, "real keychain with no page loaded after 8s shows hint once");
        assert!(rt.state.first_load.is_none(), "hint fires only once");
        rt.update(|s, tx| shown = keychain_hint(s, tx));
        assert!(!shown);
    }
}
