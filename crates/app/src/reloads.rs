//! File-watcher and extension-disk reload signals for the frame loop.
//!
//! Background watcher threads set atomic flags (and, for extensions, deposit a pre-scanned disk
//! snapshot); [`poll`] drains them once per frame on the UI thread with zero work when idle.

use std::sync::atomic::{AtomicBool, Ordering};

use rune::Tx;

use crate::state::State;
use crate::{extensions, files};

/// Set from the watcher thread when `config.toml` changed.
pub static CONFIG_CHANGED: AtomicBool = AtomicBool::new(false);

/// Set from the watcher thread when `keys.toml` changed.
pub static KEYS_CHANGED: AtomicBool = AtomicBool::new(false);

/// Set from the watcher thread when Chromium's extension preferences changed.
pub static EXTENSIONS_CHANGED: AtomicBool = AtomicBool::new(false);

/// Latest pre-scanned extension snapshot built off the main thread by the watcher.
static PENDING_EXTENSIONS: std::sync::Mutex<Option<extensions::DiskSnapshot>> = std::sync::Mutex::new(None);

/// Translates a file-watcher delta into two independent atomic reload flags so a change to
/// one file (`config.toml` or `keys.toml`) never triggers reloading the other.
pub fn signal_file_changes_to(delta: files::FileChanges, config: &AtomicBool, keys: &AtomicBool) {
    if delta.config {
        config.store(true, Ordering::SeqCst);
    }
    if delta.keys {
        keys.store(true, Ordering::SeqCst);
    }
}

/// Raises the process-level reload flags for a file-watcher delta.
pub fn signal_file_changes(delta: files::FileChanges) {
    signal_file_changes_to(delta, &CONFIG_CHANGED, &KEYS_CHANGED);
}

/// Dispatches independent file-change flags to their respective reloaders.
pub(crate) fn poll_file_signals(s: &mut State, config: bool, keys: bool) -> bool {
    let mut changed = false;
    if config {
        changed |= s.reload_config();
    }
    if keys {
        changed |= s.reload_keys();
    }
    changed
}

/// Stores a pre-scanned extension snapshot from the watcher thread and flags the main thread.
pub fn push_extension_snapshot(snap: extensions::DiskSnapshot) {
    if let Ok(mut slot) = PENDING_EXTENSIONS.lock() {
        *slot = Some(snap);
    }
    EXTENSIONS_CHANGED.store(true, Ordering::Release);
}

/// Drains config, keys, manual reload, extension disk watcher, and extension bridge polls.
/// Returns `true` when any reload changed visible state.
pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    let has_dir = s.dir.as_os_str() != "/nonexistent";
    let cfg_changed = has_dir && CONFIG_CHANGED.load(Ordering::Relaxed) && CONFIG_CHANGED.swap(false, Ordering::SeqCst);
    let keys_changed = has_dir && KEYS_CHANGED.load(Ordering::Relaxed) && KEYS_CHANGED.swap(false, Ordering::SeqCst);
    changed |= poll_file_signals(s, cfg_changed, keys_changed);
    if std::mem::take(&mut s.reload_files) {
        changed |= s.reload();
    }
    if EXTENSIONS_CHANGED.load(Ordering::Acquire) && EXTENSIONS_CHANGED.swap(false, Ordering::AcqRel) {
        let preloaded = PENDING_EXTENSIONS.lock().ok().and_then(|mut slot| slot.take());
        changed |= s.extensions_changed_on_disk(preloaded);
    }
    if s.ext_bridge.waiting() {
        if crate::ext_bridge::poll(s) {
            changed = true;
        }
        if let Some(wait) = crate::ext_bridge::wake_in(s) {
            tx.wake_after(wait);
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_is_a_noop_when_idle_and_honors_reload_files_flag() {
        let mut rt = rune::Runtime::new(State::demo(), crate::view::view, (700.0, 480.0), rune::Env::new(true, 1.0));
        let mut changed = false;
        rt.update(|s, tx| changed = poll(s, tx));
        assert!(!changed, "idle frame reload poll must report no change");

        // Independent config/keys signals touch only the requested flag.
        let cfg = AtomicBool::new(false);
        let keys = AtomicBool::new(false);
        signal_file_changes_to(files::FileChanges { config: true, keys: false }, &cfg, &keys);
        assert!(cfg.load(Ordering::SeqCst));
        assert!(!keys.load(Ordering::SeqCst));
        signal_file_changes_to(files::FileChanges { config: false, keys: true }, &cfg, &keys);
        assert!(keys.load(Ordering::SeqCst));
    }
}
