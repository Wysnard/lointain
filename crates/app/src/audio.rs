//! Tab audio state, per-tab mute, and session-only site mute (strictly isolated between normal
//! and private browsing, cleared on exit and when private browsing ends).
//!
//! Real audio playback signals arrive event-driven via [`lointain_engine::Event::Audio`], and
//! muting is applied through [`lointain_engine::Command::SetAudioMuted`] (zero polling).

use std::collections::{HashMap, HashSet};

use lointain_core::{TabId, url};
use lointain_engine::{Command, PageKey};

use crate::state::State;

/// Visual state of a tab's audio indicator when one should be shown.
/// Silent, unmuted tabs return `None` (no speaker control and no extra gutter).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indicator {
    /// Tab is currently producing audible output (waves speaker; click mutes).
    Playing,
    /// Tab is effectively muted (crossed speaker; click unmutes).
    /// `by_site` is true when a session site-mute rule currently applies to this tab's host.
    Muted { by_site: bool },
}

/// Session-only tab audio and mute state held on [`State`]. Never persisted to disk.
#[derive(Default)]
pub struct AudioState {
    /// Tabs Chromium currently reports as producing audio.
    pub playing: HashSet<TabId>,
    /// Tabs explicitly muted at the tab level (speaker button, "Mute tab", or "Mute other tabs").
    pub tab_muted: HashSet<TabId>,
    /// Tabs explicitly unmuted while their current hostname is site-muted, so unmuting a tab
    /// always produces an immediate audible result instead of silently doing nothing.
    pub tab_unmuted_override: HashSet<TabId>,
    /// Lowercase hostnames muted at the site level for normal Spaces (cleared on exit).
    pub site_muted_normal: HashSet<String>,
    /// Lowercase hostnames muted at the site level for Private browsing (isolated from normal
    /// Spaces; cleared when private browsing ends and on exit).
    pub site_muted_private: HashSet<String>,
    /// Last mute state sent to Chromium for each live created tab, preventing redundant
    /// `Command::SetAudioMuted` traffic and keeping unmuted tab creation zero-overhead.
    applied_muted: HashMap<TabId, bool>,
}

/// One tab's sound: playing, and the person's own choices for it.
#[derive(Clone, Copy, Default)]
pub struct TabSound {
    pub playing: bool,
    pub muted: bool,
    pub unmuted: bool,
}

impl AudioState {
    /// Normalized lowercase hostname for `id`, or `None` for native/non-host URLs.
    pub fn tab_host(s: &State, id: TabId) -> Option<String> {
        if s.is_native_tab(id) {
            return None;
        }
        s.b.tab(id)
            .and_then(|t| url::host(&t.url))
            .map(|h| h.to_ascii_lowercase())
    }

    fn site_set(&self, private: bool) -> &HashSet<String> {
        if private { &self.site_muted_private } else { &self.site_muted_normal }
    }

    fn site_set_mut(&mut self, private: bool) -> &mut HashSet<String> {
        if private { &mut self.site_muted_private } else { &mut self.site_muted_normal }
    }

    pub fn is_playing(&self, id: TabId) -> bool {
        self.playing.contains(&id)
    }

    pub fn is_tab_muted(&self, id: TabId) -> bool {
        self.tab_muted.contains(&id)
    }

    pub fn is_site_muted(&self, s: &State, id: TabId) -> bool {
        let Some(host) = Self::tab_host(s, id) else { return false };
        self.site_set(s.b.is_private(id)).contains(&host)
    }

    /// True when `id` is currently muted by a site-mute rule (not overridden by a per-tab unmute).
    pub fn is_muted_by_site(&self, s: &State, id: TabId) -> bool {
        self.is_site_muted(s, id) && !self.tab_unmuted_override.contains(&id)
    }

    /// Effective mute state of `id` in Chromium.
    pub fn effective_muted(&self, s: &State, id: TabId) -> bool {
        if s.is_native_tab(id) {
            return false;
        }
        if self.tab_unmuted_override.contains(&id) {
            return false;
        }
        self.tab_muted.contains(&id) || self.is_site_muted(s, id)
    }

    /// True when `id` is currently producing unmuted audio.
    pub fn is_audible(&self, s: &State, id: TabId) -> bool {
        self.playing.contains(&id) && !self.effective_muted(s, id)
    }

    /// Indicator to render for `id`, or `None` for silent unmuted / closed / native tabs.
    pub fn indicator(&self, s: &State, id: TabId) -> Option<Indicator> {
        if self.playing.is_empty() && self.tab_muted.is_empty() && self.site_muted_normal.is_empty() && self.site_muted_private.is_empty() {
            return None;
        }
        if s.is_native_tab(id) {
            return None;
        }
        if !s.b.tab(id).is_some_and(|t| t.open) {
            return None;
        }
        if self.effective_muted(s, id) {
            Some(Indicator::Muted { by_site: self.is_muted_by_site(s, id) })
        } else if self.playing.contains(&id) {
            Some(Indicator::Playing)
        } else {
            None
        }
    }

    /// Accessible label and tooltip for the tab's speaker toggle button.
    pub fn button_label(&self, s: &State, id: TabId) -> String {
        match self.indicator(s, id) {
            Some(Indicator::Playing) => "Mute tab".into(),
            Some(Indicator::Muted { by_site: true }) => match Self::tab_host(s, id) {
                Some(host) => format!("Unmute tab (site muted: {host})"),
                None => "Unmute tab (site muted)".into(),
            },
            Some(Indicator::Muted { by_site: false }) => "Unmute tab".into(),
            None => String::new(),
        }
    }

    /// Currently audible tabs other than `exclude` within the exact same privacy context
    /// (normal Spaces stay normal; private browsing stays private).
    pub fn other_audible_tabs(&self, s: &State, exclude: TabId) -> Vec<TabId> {
        let priv_ctx = s.b.is_private(exclude);
        let mut out: Vec<TabId> = self
            .playing
            .iter()
            .copied()
            .filter(|&id| id != exclude && s.b.tab(id).is_some() && s.b.is_private(id) == priv_ctx && !self.effective_muted(s, id))
            .collect();
        out.sort();
        out
    }

    /// Drops all per-tab audio state when a tab is closed or removed.
    pub fn forget_tab(&mut self, id: TabId) {
        self.playing.remove(&id);
        self.tab_muted.remove(&id);
        self.tab_unmuted_override.remove(&id);
        self.applied_muted.remove(&id);
    }

    /// What to keep of a closed tab's sound while its page waits, hidden (`held.rs`).
    pub fn sound_of(&self, id: TabId) -> TabSound {
        TabSound { playing: self.playing.contains(&id), muted: self.tab_muted.contains(&id), unmuted: self.tab_unmuted_override.contains(&id) }
    }

    /// Gives a tab whose page Undo brought back its sound choices. The page was muted while it
    /// waited, whatever they are: `sync_tab_audio_mute` then says what it should be.
    pub fn restore_sound(&mut self, id: TabId, sound: TabSound) {
        for (set, on) in [(&mut self.playing, sound.playing), (&mut self.tab_muted, sound.muted), (&mut self.tab_unmuted_override, sound.unmuted)] {
            if on {
                set.insert(id);
            } else {
                set.remove(&id);
            }
        }
        self.applied_muted.insert(id, true);
    }

    /// Clears transient playback and applied-CEF state when a tab is put to sleep while
    /// preserving the user's mute choice so waking the tab restores it cleanly.
    pub fn on_tab_slept(&mut self, id: TabId) {
        self.playing.remove(&id);
        self.applied_muted.remove(&id);
    }

    /// Clears playback state when a tab's renderer crashes.
    pub fn on_tab_crashed(&mut self, id: TabId) {
        self.playing.remove(&id);
    }

    /// Clears all private audio state and private site-mute rules when private browsing ends.
    pub fn on_private_ended(&mut self, closed_tabs: &[TabId]) {
        self.site_muted_private.clear();
        for &id in closed_tabs {
            self.forget_tab(id);
        }
    }

    /// Seeds playing/muted state for headless scenes and tests.
    pub fn seed_playing(&mut self, id: TabId) {
        self.playing.insert(id);
    }

    pub fn seed_muted(&mut self, id: TabId) {
        self.tab_muted.insert(id);
        self.tab_unmuted_override.remove(&id);
    }

    pub fn seed_site_muted(&mut self, host: impl Into<String>, private: bool) {
        self.site_set_mut(private).insert(host.into().to_ascii_lowercase());
    }
}

impl State {
    /// Applies `id`'s effective mute state to Chromium if `id` currently has a live CEF page and
    /// the effective state differs from what Chromium last received.
    pub fn sync_tab_audio_mute(&mut self, id: TabId) {
        if !self.pages.is_live(id) || self.is_native_tab(id) {
            return;
        }
        let desired = self.audio.effective_muted(self, id);
        let prev = self.audio.applied_muted.get(&id).copied().unwrap_or(false);
        if desired != prev {
            self.audio.applied_muted.insert(id, desired);
            self.engine.send(Command::SetAudioMuted { tab: id.into(), muted: desired });
        }
    }

    /// Toggles mute for a single tab without selecting or waking it.
    /// When the tab is muted via a site-mute rule, unmuting records a per-tab unmute override so
    /// clicking Unmute always makes the tab audible immediately.
    pub fn toggle_tab_mute(&mut self, id: TabId) -> bool {
        if self.b.tab(id).is_none() || self.is_native_tab(id) {
            return false;
        }
        let was_muted = self.audio.effective_muted(self, id);
        if was_muted {
            self.audio.tab_muted.remove(&id);
            if self.audio.is_site_muted(self, id) {
                self.audio.tab_unmuted_override.insert(id);
            } else {
                self.audio.tab_unmuted_override.remove(&id);
            }
        } else {
            self.audio.tab_unmuted_override.remove(&id);
            self.audio.tab_muted.insert(id);
        }
        self.sync_tab_audio_mute(id);
        true
    }

    /// Toggles session-only site mute for `id`'s hostname across all current and future tabs in
    /// the same privacy context (normal vs private).
    pub fn toggle_site_mute(&mut self, id: TabId) -> bool {
        let Some(host) = AudioState::tab_host(self, id) else { return false };
        let priv_ctx = self.b.is_private(id);
        let now_muted = if self.audio.site_set(priv_ctx).contains(&host) {
            self.audio.site_set_mut(priv_ctx).remove(&host);
            false
        } else {
            self.audio.site_set_mut(priv_ctx).insert(host.clone());
            true
        };
        let matching: Vec<TabId> = self
            .b
            .tabs
            .keys()
            .copied()
            .filter(|&tid| {
                self.b.is_private(tid) == priv_ctx
                    && AudioState::tab_host(self, tid).as_deref() == Some(host.as_str())
            })
            .collect();
        for tid in matching {
            self.audio.tab_unmuted_override.remove(&tid);
            if !now_muted {
                // Unmuting the site also clears explicit per-tab mute on tabs of that host so
                // "Unmute site" always restores sound cleanly instead of appearing to do nothing.
                self.audio.tab_muted.remove(&tid);
            }
            self.sync_tab_audio_mute(tid);
        }
        true
    }

    /// Mutes every other currently audible tab in the same privacy context as `exclude`.
    pub fn mute_other_tabs(&mut self, exclude: TabId) -> usize {
        let targets = self.audio.other_audible_tabs(self, exclude);
        let count = targets.len();
        for tid in targets {
            self.audio.tab_unmuted_override.remove(&tid);
            self.audio.tab_muted.insert(tid);
            self.sync_tab_audio_mute(tid);
        }
        count
    }

    /// Handles an [`lointain_engine::Event::Audio`] transition from Chromium. Returns `false` when
    /// the tab's playing state did not change (costing zero redraws).
    pub fn on_audio_event(&mut self, tab: PageKey, playing: bool) -> bool {
        let Some(id) = tab.tab().filter(|id| self.has_live_page(*id)) else { return false };
        if playing {
            self.audio.playing.insert(id)
        } else {
            self.audio.playing.remove(&id)
        }
    }

    /// Updates audio/site-mute state when `id` navigates to a new URL.
    pub fn on_tab_audio_navigated(&mut self, id: TabId, old_host: Option<&str>, new_host: Option<&str>) {
        let old_l = old_host.map(str::to_ascii_lowercase);
        let new_l = new_host.map(str::to_ascii_lowercase);
        if old_l != new_l {
            self.audio.playing.remove(&id);
            self.audio.tab_unmuted_override.remove(&id);
            self.sync_tab_audio_mute(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lointain_core::Browser;
    use lointain_core::config::Config;
    use lointain_core::theme::Theme;
    use lointain_engine::seam::Replay;
    use std::path::PathBuf;

    fn test_state() -> (State, std::rc::Rc<std::cell::RefCell<Replay>>) {
        let (engine, replay) = Replay::shared(vec![]);
        let b = Browser::new("Personal");
        let mut s = State::with(
            PathBuf::from("/nonexistent"),
            Config::default(),
            Theme::default_theme(),
            b,
            vec![],
            engine,
        );
        s.engine_live = true;
        (s, replay)
    }

    #[test]
    fn site_mute_applies_to_current_and_future_tabs_and_unmute_tab_never_does_nothing() {
        let (mut s, replay) = test_state();
        let sp = s.b.active_space;
        let t1 = s.b.new_tab(sp, "https://music.example.com/a").unwrap();
        let t2 = s.b.new_tab(sp, "https://music.example.com/b").unwrap();
        let other = s.b.new_tab(sp, "https://news.example.com/").unwrap();
        for id in [t1, t2, other] {
            s.pages.attach_live(id, s.b.tab_jar(id));
        }

        // Mute site on t1: mutes both t1 and t2, leaves other untouched.
        assert!(s.toggle_site_mute(t1));
        assert!(s.audio.effective_muted(&s, t1));
        assert!(s.audio.effective_muted(&s, t2));
        assert!(s.audio.is_muted_by_site(&s, t1));
        assert!(!s.audio.effective_muted(&s, other));

        // Future tab on same host starts muted when its CEF page is created.
        let t3 = s.b.new_tab(sp, "https://music.example.com/c").unwrap();
        s.ensure_engine_tab(t3);
        assert!(s.audio.effective_muted(&s, t3));
        assert!(
            replay.borrow().sent.contains(&Command::SetAudioMuted { tab: t3.into(), muted: true }),
            "future tab on muted site must send SetAudioMuted(true)"
        );

        // Clicking Unmute tab on a site-muted tab MUST actually unmute it (never do nothing!).
        assert!(s.toggle_tab_mute(t1));
        assert!(!s.audio.effective_muted(&s, t1));
        assert!(s.audio.effective_muted(&s, t2));
        assert!(
            replay.borrow().sent.contains(&Command::SetAudioMuted { tab: t1.into(), muted: false }),
            "unmuting a site-muted tab must send SetAudioMuted(false)"
        );

        // Unmute site clears site rule and restores all tabs on that host.
        assert!(s.toggle_site_mute(t2));
        assert!(!s.audio.is_site_muted(&s, t1));
        assert!(!s.audio.effective_muted(&s, t2));
        assert!(!s.audio.effective_muted(&s, t3));
    }

    #[test]
    fn private_site_mute_is_isolated_and_cleared_on_end_private() {
        let (mut s, _replay) = test_state();
        let sp = s.b.active_space;
        let normal = s.b.new_tab(sp, "https://video.example.com/watch").unwrap();
        s.pages.attach_live(normal, s.b.tab_jar(normal));

        s.open_private();
        let psp = s.b.active_space;
        let priv_tab = s.b.new_tab(psp, "https://video.example.com/watch").unwrap();
        s.pages.attach_live(priv_tab, s.b.tab_jar(priv_tab));

        // Muting site in private does NOT affect normal tab on same host.
        assert!(s.toggle_site_mute(priv_tab));
        assert!(s.audio.effective_muted(&s, priv_tab));
        assert!(!s.audio.effective_muted(&s, normal));

        // Ending private clears private site mutes.
        s.end_private();
        s.open_private();
        let psp2 = s.b.active_space;
        let priv_tab2 = s.b.new_tab(psp2, "https://video.example.com/watch").unwrap();
        assert!(!s.audio.is_site_muted(&s, priv_tab2));
        assert!(!s.audio.effective_muted(&s, priv_tab2));
    }

    #[test]
    fn mute_other_tabs_only_mutes_currently_audible_others_in_same_privacy_context() {
        let (mut s, _replay) = test_state();
        let sp = s.b.active_space;
        let a = s.b.new_tab(sp, "https://a.example.com/").unwrap();
        let b = s.b.new_tab(sp, "https://b.example.com/").unwrap();
        let silent = s.b.new_tab(sp, "https://c.example.com/").unwrap();
        for id in [a, b, silent] {
            s.pages.attach_live(id, s.b.tab_jar(id));
        }
        s.on_audio_event(a.into(), true);
        s.on_audio_event(b.into(), true);

        s.open_private();
        let psp = s.b.active_space;
        let priv_playing = s.b.new_tab(psp, "https://p.example.com/").unwrap();
        s.pages.attach_live(priv_playing, s.b.tab_jar(priv_playing));
        s.on_audio_event(priv_playing.into(), true);

        // Mute other tabs from `a` (normal): mutes `b` only, not `a`, not `silent`, not `priv_playing`.
        assert_eq!(s.mute_other_tabs(a), 1);
        assert!(!s.audio.effective_muted(&s, a));
        assert!(s.audio.effective_muted(&s, b));
        assert!(!s.audio.effective_muted(&s, silent));
        assert!(!s.audio.effective_muted(&s, priv_playing));
    }

    #[test]
    fn sleep_and_wake_preserves_mute_and_reapplies_on_wake() {
        let (mut s, replay) = test_state();
        let sp = s.b.active_space;
        let t1 = s.b.new_tab(sp, "https://radio.example.com/").unwrap();
        let t2 = s.b.new_tab(sp, "https://docs.example.com/").unwrap();
        for id in [t1, t2] {
            s.pages.attach_live(id, s.b.tab_jar(id));
        }
        s.on_audio_event(t1.into(), true);
        assert!(s.toggle_tab_mute(t1));

        // Sleep t1: clears playing, keeps tab_muted.
        s.pages.take_live(t1);
        s.audio.on_tab_slept(t1);
        assert!(!s.audio.is_playing(t1));
        assert!(s.audio.effective_muted(&s, t1));

        // Wake t1: ensure_engine_tab re-applies SetAudioMuted(true).
        let before = replay.borrow().sent.len();
        s.ensure_engine_tab(t1);
        let sent_after = &replay.borrow().sent[before..];
        assert!(sent_after.contains(&Command::SetAudioMuted { tab: t1.into(), muted: true }));
    }
}
