use super::*;

// ---------------------------------------------------------------------------------------------
// Tab audio mute & event-driven audio signals (CefBrowserHost::SetAudioMuted + CDP Media/WebAudio)

thread_local! {
    /// Desired mute state for tabs before `on_after_created` finishes (or while queued in `PENDING`).
    pub(crate) static PENDING_MUTE: RefCell<HashMap<TabKey, bool>> = RefCell::new(HashMap::new());
    /// DevTools observer registrations created on `on_after_created` for event-driven audio signals.
    pub(crate) static AUDIO_CDP_REG: RefCell<HashMap<TabKey, Registration>> = RefCell::new(HashMap::new());
}

static AUDIO_TRACKERS: LazyLock<Mutex<HashMap<TabKey, TabAudioTracker>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Mutes (`true`) or unmutes (`false`) `key`'s Chromium page via `CefBrowserHost::SetAudioMuted`.
/// If the browser is still starting, the state is remembered and applied in `on_after_created`.
pub fn set_audio_muted(key: TabKey, muted: bool) {
    PENDING_MUTE.with(|m| {
        if muted {
            m.borrow_mut().insert(key, true);
        } else {
            m.borrow_mut().remove(&key);
        }
    });
    with_browser(key, |b| {
        if let Some(h) = b.host() {
            h.set_audio_muted(if muted { 1 } else { 0 });
        }
    });
    if debug() {
        eprintln!("[audio] tab={key} set_audio_muted={muted}");
    }
}

/// Registers the single shared [`LointainDevToolsObserver`] on `host` for `shared`'s tab,
/// ensuring at most one observer exists per tab (preventing duplicate `CdpResult`s and leaked
/// internal `SITE_CDP_BASE` responses). Returns `true` if the observer was newly attached.
pub(crate) fn ensure_devtools_observer(shared: &SharedKey, host: &BrowserHost) -> bool {
    let key = key_of(shared);
    AUDIO_CDP_REG.with(|regs| {
        if regs.borrow().contains_key(&key) {
            return false;
        }
        let mut obs = LointainDevToolsObserver::new(shared.clone());
        if let Some(reg) = host.add_dev_tools_message_observer(Some(&mut obs)) {
            regs.borrow_mut().insert(key, reg);
            return true;
        }
        false
    })
}

/// Attaches the DevTools observer and subscribes to `Media.enable` and `WebAudio.enable` so
/// Chromium pushes real audio-playback transitions without any polling.
pub(crate) fn subscribe_audio_events(shared: &SharedKey, host: &BrowserHost) {
    let key = key_of(shared);
    if ensure_devtools_observer(shared, host) {
        for method in ["Media.enable", "WebAudio.enable"] {
            let id = next_site_cdp_id();
            PENDING_SITE_CDP.lock().unwrap().insert(id, SiteCdpOp::AudioSubscribe { tab: key });
            let msg = serde_json::json!({ "id": id, "method": method, "params": {} }).to_string();
            if host.send_dev_tools_message(Some(msg.as_bytes())) == 0 {
                PENDING_SITE_CDP.lock().unwrap().remove(&id);
            }
        }
    }
}

/// Clears tracked audio state for `key` (navigation, crash, or close). When `emit_stop` is true
/// and the tab was previously reported as playing, emits `Event::Audio { tab: key, playing: false }`.
pub(crate) fn clear_tab_audio(key: TabKey, emit_stop: bool) {
    let was_playing = AUDIO_TRACKERS.lock().unwrap().remove(&key).is_some_and(|t| t.emitted_playing);
    if emit_stop && was_playing {
        emit(Event::Audio { tab: key, playing: false });
    }
}

/// The page kept its sound state under `from`; it now goes by `to` ([`promote_tab`]).
pub(crate) fn rekey_tab_audio(from: TabKey, to: TabKey) {
    let mut map = AUDIO_TRACKERS.lock().unwrap();
    if let Some(t) = map.remove(&from) {
        map.insert(to, t);
    }
}

pub(crate) fn on_audio_cdp_event(key: TabKey, method: &str, params_json: &str) -> Option<bool> {
    let mut map = AUDIO_TRACKERS.lock().unwrap();
    let tracker = map.entry(key).or_default();
    let changed = tracker.handle_event(method, params_json);
    if let Some(playing) = changed && debug() {
        eprintln!("[audio] tab={key} playing={playing} ({method})");
    }
    changed
}

#[derive(Default)]
struct MediaPlayerState {
    playing: bool,
    /// `Some(true)` once audio tracks/codec are reported, `Some(false)` for confirmed video-only
    /// players with empty audio tracks, `None` before track metadata arrives.
    has_audio: Option<bool>,
}

/// Pure, event-driven per-tab tracker combining Chromium's CDP `Media` and `WebAudio` events.
/// Returns `Some(playing)` strictly when the tab's aggregate audible state transitions.
#[derive(Default)]
struct TabAudioTracker {
    players: HashMap<String, MediaPlayerState>,
    webaudio_running: std::collections::HashSet<String>,
    emitted_playing: bool,
}

impl TabAudioTracker {
    fn is_playing(&self) -> bool {
        !self.webaudio_running.is_empty()
            || self.players.values().any(|p| p.playing && p.has_audio != Some(false))
    }

    fn handle_event(&mut self, method: &str, params_json: &str) -> Option<bool> {
        let v: serde_json::Value = serde_json::from_str(params_json).ok()?;
        match method {
            "Media.playerEventsAdded" => {
                let pid = v.get("playerId")?.as_str()?;
                let events = v.get("events")?.as_array()?;
                let mut destroyed = false;
                let entry = self.players.entry(pid.to_string()).or_default();
                for ev in events {
                    let raw = ev.get("value").and_then(|x| x.as_str()).unwrap_or("");
                    let val = raw.trim().trim_matches('"');
                    match val {
                        "kPlay" => entry.playing = true,
                        "kPause" | "kEnded" | "kSuspended" => entry.playing = false,
                        "kWebMediaPlayerDestroyed" => {
                            entry.playing = false;
                            destroyed = true;
                        }
                        _ => {}
                    }
                }
                if destroyed {
                    self.players.remove(pid);
                }
            }
            "Media.playerPropertiesChanged" => {
                let pid = v.get("playerId")?.as_str()?;
                let props = v.get("properties")?.as_array()?;
                let entry = self.players.entry(pid.to_string()).or_default();
                for prop in props {
                    let name = prop.get("name").and_then(|x| x.as_str()).unwrap_or("");
                    let val = prop.get("value").and_then(|x| x.as_str()).unwrap_or("").trim();
                    match name {
                        "kAudioTracks" => {
                            let empty = val.is_empty() || val == "[]" || val == "null";
                            entry.has_audio = Some(!empty);
                        }
                        "kAudioCodecName" | "kAudioDecoderName" => {
                            let clean = val.trim_matches('"');
                            if !clean.is_empty() && !clean.eq_ignore_ascii_case("unknown") {
                                entry.has_audio = Some(true);
                            }
                        }
                        "kIsAudioDecodingUnsupported" if val == "true" => {
                            entry.has_audio = Some(false);
                        }
                        _ => {}
                    }
                }
            }
            "Media.playerErrorsRaised" => {
                if let Some(pid) = v.get("playerId").and_then(|x| x.as_str())
                    && let Some(p) = self.players.get_mut(pid)
                {
                    p.playing = false;
                }
            }
            "WebAudio.contextCreated" | "WebAudio.contextChanged" => {
                let ctx = v.get("context")?;
                let cid = ctx.get("contextId")?.as_str()?;
                let state = ctx.get("contextState").and_then(|x| x.as_str()).unwrap_or("");
                if state == "running" {
                    self.webaudio_running.insert(cid.to_string());
                } else {
                    self.webaudio_running.remove(cid);
                }
            }
            "WebAudio.contextWillBeDestroyed" => {
                if let Some(cid) = v.get("contextId").and_then(|x| x.as_str()) {
                    self.webaudio_running.remove(cid);
                }
            }
            _ => return None,
        }
        let now = self.is_playing();
        if now != self.emitted_playing {
            self.emitted_playing = now;
            Some(now)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod audio_tracker_tests {
    use super::TabAudioTracker;

    #[test]
    fn media_play_pause_ended_and_dedup_emit_only_on_transitions() {
        let mut t = TabAudioTracker::default();
        assert_eq!(
            t.handle_event(
                "Media.playerEventsAdded",
                r#"{"playerId":"p1","events":[{"value":"\"kPlay\""}]}"#,
            ),
            Some(true)
        );
        // Repeated kPlay does not emit a duplicate event.
        assert_eq!(
            t.handle_event(
                "Media.playerEventsAdded",
                r#"{"playerId":"p1","events":[{"value":"\"kPlay\""}]}"#,
            ),
            None
        );
        assert_eq!(
            t.handle_event(
                "Media.playerEventsAdded",
                r#"{"playerId":"p1","events":[{"value":"\"kPause\""}]}"#,
            ),
            Some(false)
        );
        // Repeated pause does not emit.
        assert_eq!(
            t.handle_event(
                "Media.playerEventsAdded",
                r#"{"playerId":"p1","events":[{"value":"\"kEnded\""}]}"#,
            ),
            None
        );
    }

    #[test]
    fn video_only_player_with_empty_audio_tracks_is_not_audible() {
        let mut t = TabAudioTracker::default();
        assert_eq!(
            t.handle_event(
                "Media.playerPropertiesChanged",
                r#"{"playerId":"v1","properties":[{"name":"kAudioTracks","value":"[]"}]}"#,
            ),
            None
        );
        assert_eq!(
            t.handle_event(
                "Media.playerEventsAdded",
                r#"{"playerId":"v1","events":[{"value":"\"kPlay\""}]}"#,
            ),
            None
        );
    }

    #[test]
    fn webaudio_running_and_suspended_transitions() {
        let mut t = TabAudioTracker::default();
        assert_eq!(
            t.handle_event(
                "WebAudio.contextCreated",
                r#"{"context":{"contextId":"c1","contextState":"suspended"}}"#,
            ),
            None
        );
        assert_eq!(
            t.handle_event(
                "WebAudio.contextChanged",
                r#"{"context":{"contextId":"c1","contextState":"running"}}"#,
            ),
            Some(true)
        );
        assert_eq!(
            t.handle_event("WebAudio.contextWillBeDestroyed", r#"{"contextId":"c1"}"#),
            Some(false)
        );
    }

    #[test]
    fn quoted_unknown_audio_codec_is_not_treated_as_valid_audio() {
        let mut t = TabAudioTracker::default();
        assert_eq!(
            t.handle_event(
                "Media.playerPropertiesChanged",
                r#"{"playerId":"v2","properties":[{"name":"kAudioTracks","value":"[]"},{"name":"kAudioCodecName","value":"\"unknown\""}]}"#,
            ),
            None
        );
        assert_eq!(
            t.handle_event(
                "Media.playerEventsAdded",
                r#"{"playerId":"v2","events":[{"value":"\"kPlay\""}]}"#,
            ),
            None,
            "quoted \"unknown\" codec must not flip video-only player to audible"
        );
    }
}
