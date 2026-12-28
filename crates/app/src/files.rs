//! The config folder (`~/Library/Application Support/Lointain`), first-run defaults, a watcher
//! thread for live reload, and session saving. No file I/O happens on the UI thread's frames:
//! reads happen on load and reload, writes on a background thread.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use lointain_core::config::{self, Config};
use lointain_core::session::Saved;

pub fn config_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("LOINTAIN_HOME") {
        return PathBuf::from(dir);
    }
    home().join("Library/Application Support/Lointain")
}

fn home() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("/tmp"))
}

/// Writes the default files the first time, so there is something to open and edit.
pub fn ensure_defaults(dir: &Path) {
    let _ = std::fs::create_dir_all(dir.join("mods"));
    let _ = std::fs::create_dir_all(dir.join("extensions"));
    write_if_missing(&dir.join("config.toml"), config::DEFAULT_FILE);
    ensure_keys_file(dir);
    write_if_missing(&dir.join("README.md"), README);
    for (name, src) in crate::mods::EXAMPLES {
        write_if_missing(&dir.join("mods").join(name), src);
    }
}

/// Writes the commented keys.toml once, so there is a file to open and edit.
pub fn ensure_keys_file(dir: &Path) {
    write_if_missing(&dir.join("keys.toml"), lointain_core::keys::DEFAULT_FILE);
}

/// keys.toml over the defaults; the defaults when there is no file. `Err` names the mistake.
pub fn load_keys(dir: &Path) -> Result<lointain_core::keys::Keymap, String> {
    let actions: Vec<&str> = lointain_core::commands::Action::ALL.iter().map(|a| a.id()).collect();
    match std::fs::read_to_string(dir.join("keys.toml")) {
        Ok(src) => lointain_core::keys::Keymap::parse(&src, &actions),
        Err(_) => Ok(Default::default()),
    }
}

/// Minimal local UI state marker for the copy-link shortcut hint (no URL stored).
pub const COPY_HINT_LEARNED_FILE: &str = ".copy-shortcut-learned";

/// True when the user has already copied a valid URL using the keyboard shortcut in normal mode.
pub fn read_copy_hint_learned(dir: &Path) -> bool {
    dir.as_os_str() != "/nonexistent" && dir.join(COPY_HINT_LEARNED_FILE).exists()
}

/// Persists the copy-shortcut learned marker off the UI thread (atomic write, no URL stored).
pub fn save_copy_hint_learned(dir: &Path) {
    if dir.as_os_str() == "/nonexistent" || !dir.is_dir() {
        return;
    }
    let file = dir.join(COPY_HINT_LEARNED_FILE);
    std::thread::spawn(move || {
        let tmp = file.with_extension("tmp");
        if std::fs::write(&tmp, "1\n").is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
    });
}

/// The window's place from the last run (`window.json`), if there is one.
pub fn read_window(dir: &Path) -> Option<lointain_core::window::Saved> {
    serde_json::from_slice(&std::fs::read(dir.join("window.json")).ok()?).ok()
}

/// Keeps the window's place, off the UI thread (a tiny file, written when the window settles).
pub fn save_window(dir: &Path, w: lointain_core::window::Saved) {
    let file = dir.join("window.json");
    std::thread::spawn(move || {
        if let Ok(json) = serde_json::to_vec(&w) {
            let tmp = file.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &file);
            }
        }
    });
}

/// Where the person put the agent's pill (`agent-pill.json`), if they moved it.
pub fn read_agent_place(dir: &Path) -> Option<lointain_core::agent_place::Place> {
    serde_json::from_slice::<lointain_core::agent_place::Place>(&std::fs::read(dir.join("agent-pill.json")).ok()?).ok()?.sound()
}

/// Keeps it, written at once: a few bytes, when it is let go of.
pub fn save_agent_place(dir: &Path, place: lointain_core::agent_place::Place) {
    let (file, tmp) = (dir.join("agent-pill.json"), dir.join("agent-pill.json.tmp"));
    if let Ok(json) = serde_json::to_vec(&place)
        && std::fs::write(&tmp, json).is_ok()
    {
        let _ = std::fs::rename(&tmp, &file);
    }
}

fn write_if_missing(path: &Path, contents: &str) {
    if !path.exists() {
        let _ = std::fs::write(path, contents);
    }
}

const README: &str = "# Lointain config\n\nOpen Settings inside Lointain with ⌘, (or `lointain://settings`) to edit appearance, search, startup, downloads, keyboard shortcuts, and extensions. Passwords, cookies, and site permissions live in Chromium settings (`chrome://settings`).\n\n- `config.toml`: settings (transparency, search engine, extensions, spaces).\n- `keys.toml`: keyboard shortcuts. Rebind or unbind any of them.\n- `mods/*.luau`: scripts that add commands to the command bar.\n- `extensions/`: put unpacked Chrome extensions here and list them in config.toml.\n\nEvery file reloads live when saved, except the `extensions` list, which applies at the next launch. The full reference is in the project's README.md.\n";

pub struct Loaded {
    pub config: Config,
    /// What went wrong reading the files, shown as a notice. The previous good values stay.
    pub problems: Vec<String>,
    /// A one-time informational notice on startup (e.g. retired config keys).
    pub notice: Option<String>,
    /// False when config.toml failed to parse and `config` is the defaults.
    pub config_ok: bool,
}

/// True when `src` sets a retired top-level `theme` or `theme_cycle` key.
fn has_retired_theme_key(src: &str) -> bool {
    let mut in_table = false;
    for l in src.lines() {
        let t = l.trim_start();
        if t.starts_with('[') {
            in_table = true;
            continue;
        }
        if in_table || t.starts_with('#') {
            continue;
        }
        for key in ["theme", "theme_cycle"] {
            if t.starts_with(key) && t[key.len()..].trim_start().starts_with('=') {
                return true;
            }
        }
    }
    false
}

/// Reads config.toml.
pub fn load(dir: &Path) -> Loaded {
    let mut problems = vec![];
    let mut notice = None;
    let mut config_ok = true;
    let config = match std::fs::read_to_string(dir.join("config.toml")) {
        Ok(src) => match Config::parse(&src) {
            Ok(cfg) => {
                let marker = dir.join(".theme-notice-shown");
                if has_retired_theme_key(&src) && !marker.exists() {
                    notice = Some("Themes are gone. Give each space its own colour with the palette button at the foot of the sidebar.".into());
                    let _ = std::fs::write(&marker, "");
                }
                cfg
            }
            Err(e) => {
                problems.push(format!("config.toml: {e}"));
                config_ok = false;
                Config::default()
            }
        },
        Err(_) => Config::default(),
    };
    Loaded { config, problems, notice, config_ok }
}

/// Expands `~` and makes relative paths relative to the config folder.
pub fn resolve(dir: &Path, p: &str) -> PathBuf {
    if p == "~" {
        return home();
    }
    if let Some(rest) = p.strip_prefix("~/") {
        return home().join(rest);
    }
    let p = PathBuf::from(p);
    if p.is_absolute() { p } else { dir.join(p) }
}

/// Startup baseline handed to the watcher thread so it can scan extension prefs, manifests,
/// and PNG icons off the main thread and suppress wakeups when non-extension Chromium prefs change.
pub struct ExtensionWatch {
    pub unpacked: Vec<PathBuf>,
    pub initial_extensions: Vec<crate::extensions::Extension>,
    pub initial_access: std::collections::HashMap<String, crate::ext_manager::ExtensionAccess>,
    pub initial_icons: std::collections::HashMap<String, rune::Pixels>,
}

/// Watches the config folder and Chromium's extension preferences; calls `changed` when a config
/// file's modified time moves, and `extensions_changed` with a pre-scanned [`crate::extensions::DiskSnapshot`]
/// only when extension metadata or site access actually changed (skipping non-extension Chromium
/// `Preferences` writes and decoding PNG icons off the main thread). Polls every 400 ms on its own thread.
pub fn watch(
    dir: PathBuf,
    ext_watch: ExtensionWatch,
    changed: impl Fn() + Send + 'static,
    extensions_changed: impl Fn(crate::extensions::DiskSnapshot) + Send + 'static,
) {
    std::thread::Builder::new()
        .name("lointain-watch".into())
        .spawn(move || {
            let mut last = stamp(&dir);
            let mut last_ext = extension_prefs_stamp(&dir);
            let profile_dir = dir.join("Profile");
            let mut last_extensions = ext_watch.initial_extensions;
            let mut last_access = ext_watch.initial_access;
            let mut icon_cache = crate::extensions::IconCache::seeded(&last_extensions, &ext_watch.initial_icons);
            loop {
                std::thread::sleep(Duration::from_millis(400));
                let now = stamp(&dir);
                if now != last {
                    last = now;
                    changed();
                }
                let now_ext = extension_prefs_stamp(&dir);
                if now_ext != last_ext {
                    last_ext = now_ext;
                    let scan = crate::extensions::scan_disk_without_icons(&ext_watch.unpacked, &profile_dir);
                    if scan.extensions == last_extensions && scan.access == last_access {
                        continue;
                    }
                    let icons = icon_cache.load(&scan.extensions);
                    last_extensions = scan.extensions.clone();
                    last_access = scan.access.clone();
                    extensions_changed(crate::extensions::DiskSnapshot {
                        extensions: scan.extensions,
                        access: scan.access,
                        icons,
                        config_ids: scan.config_ids,
                    });
                }
            }
        })
        .expect("watch thread");
}

fn extension_prefs_stamp(dir: &Path) -> Vec<(PathBuf, SystemTime, u64)> {
    let default_dir = dir.join("Profile").join("Default");
    let mut out = vec![];
    let push_meta = |out: &mut Vec<(PathBuf, SystemTime, u64)>, p: PathBuf| {
        if let Ok(meta) = std::fs::metadata(&p)
            && let Ok(m) = meta.modified()
        {
            out.push((p, m, meta.len()));
        }
    };
    for name in ["Secure Preferences", "Preferences"] {
        push_meta(&mut out, default_dir.join(name));
    }
    // Chromium unpacks Chrome Web Store installs into `Profile/Default/Extensions/<id>/<version>/`
    // immediately, while `Secure Preferences` / `Preferences` may flush many seconds later.
    let ext_root = default_dir.join("Extensions");
    push_meta(&mut out, ext_root.clone());
    if let Ok(ids) = std::fs::read_dir(&ext_root) {
        for id_entry in ids.flatten() {
            let id_path = id_entry.path();
            if id_entry.file_name().to_string_lossy().eq_ignore_ascii_case("temp") || !id_path.is_dir() {
                continue;
            }
            push_meta(&mut out, id_path.clone());
            if let Ok(versions) = std::fs::read_dir(&id_path) {
                for ver_entry in versions.flatten() {
                    let ver_path = ver_entry.path();
                    if ver_path.is_dir() {
                        push_meta(&mut out, ver_path.join("manifest.json"));
                    }
                }
            }
        }
    }
    out.sort();
    out
}

fn stamp(dir: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut out = vec![];
    for sub in ["", "mods"] {
        if let Ok(rd) = std::fs::read_dir(dir.join(sub)) {
            for e in rd.flatten() {
                let p = e.path();
                // The session and the history database (with its log) are ours, written as pages
                // open: they are no config change.
                let ours = p.file_name().is_some_and(|n| {
                    let n = n.to_string_lossy();
                    n.starts_with("session.")
                        || n.starts_with("history.")
                        || n.starts_with("history-sweep.")
                        || n.starts_with("window.")
                        || n.starts_with("last-run.")
                        || n.starts_with("agent-pill.")
                        || n.starts_with("auth.")
                        || n == ".theme-notice-shown"
                        || n == ".welcome-done"
                        || n == COPY_HINT_LEARNED_FILE
                        || n == ".copy-shortcut-learned.tmp"
                });
                if p.is_file()
                    && !ours
                    && let Ok(m) = e.metadata().and_then(|m| m.modified())
                {
                    out.push((p, m));
                }
            }
        }
    }
    out.sort();
    out
}

/// A background writer for the session file: the newest save wins, writes are atomic.
/// jars.json to write beside a session: the profile folder, the map, and its version.
pub type JarWrite = (PathBuf, lointain_core::JarMap, u64);

/// One write for a burst of saves: the last session, and the newest jars.json any of them
/// carried (by version), even when later saves carried none.
pub fn coalesce<S>(burst: Vec<(S, Option<JarWrite>)>) -> (S, Option<JarWrite>) {
    let mut jars: Option<JarWrite> = None;
    let mut last = None;
    for (s, j) in burst {
        if let Some(j) = j
            && jars.as_ref().is_none_or(|k| j.2 >= k.2)
        {
            jars = Some(j);
        }
        last = Some(s);
    }
    (last.expect("a burst has one save at least"), jars)
}

type Save = (Saved, Option<JarWrite>);

enum SaverMsg {
    Save(Box<Save>),
    /// Write what is waiting now, then answer.
    Flush(mpsc::Sender<()>),
}

/// The shortest time between two writes of the session.
const SAVE_EVERY: Duration = Duration::from_millis(500);

pub struct Saver {
    tx: mpsc::Sender<SaverMsg>,
}

impl Saver {
    pub fn new(dir: &Path) -> Saver {
        let (tx, rx) = mpsc::channel::<SaverMsg>();
        let file = dir.join("session.json");
        std::thread::Builder::new()
            .name("lointain-save".into())
            .spawn(move || {
                // Coalesce a burst: the last session, and the newest jars.json of the burst
                // (a plain save after a jar write must never drop that write).
                let mut burst: Vec<Save> = vec![];
                let mut last_write: Option<std::time::Instant> = None;
                loop {
                    // The first save after a quiet time is written at once, the next ones together.
                    let wait = last_write.map_or(Duration::ZERO, |t| SAVE_EVERY.saturating_sub(t.elapsed()));
                    let msg = if burst.is_empty() { rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected) } else { rx.recv_timeout(wait) };
                    let (flushed, done) = match msg {
                        Ok(SaverMsg::Save(s)) => {
                            burst.push(*s);
                            continue;
                        }
                        Ok(SaverMsg::Flush(answer)) => (Some(answer), false),
                        Err(mpsc::RecvTimeoutError::Timeout) => (None, false),
                        Err(mpsc::RecvTimeoutError::Disconnected) => (None, true),
                    };
                    if !burst.is_empty() {
                        write_burst(&file, std::mem::take(&mut burst));
                        last_write = Some(std::time::Instant::now());
                    }
                    if let Some(answer) = flushed {
                        let _ = answer.send(());
                    }
                    if done {
                        return;
                    }
                }
            })
            .expect("save thread");
        Saver { tx }
    }
    pub fn save(&self, s: Saved) {
        let _ = self.tx.send(SaverMsg::Save(Box::new((s, None))));
    }
    /// Saves the session and, after it, jars.json.
    pub fn save_with_jars(&self, s: Saved, jars: JarWrite) {
        let _ = self.tx.send(SaverMsg::Save(Box::new((s, Some(jars)))));
    }
    /// Waits (two seconds at most) until every save asked for is on disk. For quitting: the
    /// process ends right after, and with it the save thread.
    pub fn flush(&self) {
        let (answer, written) = mpsc::channel();
        if self.tx.send(SaverMsg::Flush(answer)).is_ok() {
            let _ = written.recv_timeout(Duration::from_secs(2));
        }
    }
}

fn write_burst(file: &Path, burst: Vec<Save>) {
    let (s, jars) = coalesce(burst);
    if let Ok(json) = serde_json::to_vec_pretty(&s) {
        let tmp = file.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, file);
        }
    }
    // jars.json follows the session it belongs to (atomically, and never over a
    // newer one: see `jars::write_jar_map_at`).
    if let Some((profile, map, version)) = jars {
        crate::jars::write_jar_map_at(&profile, &map, version);
    }
}

/// The saved session, or why it could not be read. A file that is there but does not parse is
/// moved aside to `session.broken-<seconds>.json` first, so the next save cannot overwrite the
/// only copy of someone's tabs.
pub fn read_session(dir: &Path) -> Result<Option<Saved>, String> {
    let file = dir.join("session.json");
    let Ok(bytes) = std::fs::read(&file) else { return Ok(None) };
    match serde_json::from_slice(&bytes) {
        Ok(s) => Ok(Some(s)),
        Err(e) => {
            let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let aside = dir.join(format!("session.broken-{secs}.json"));
            let kept = std::fs::rename(&file, &aside).is_ok();
            eprintln!("lointain: session.json unreadable ({e}); moved to {}", aside.display());
            Err(if kept {
                format!("Your last session could not be read ({e}). It is kept as {}.", aside.file_name().unwrap_or_default().to_string_lossy())
            } else {
                format!("Your last session could not be read ({e}).")
            })
        }
    }
}

#[cfg(test)]
mod session_file_tests {
    use super::read_session;

    /// Over random bursts of saves, some carrying jars.json and most not: the burst writes the
    /// last session and the newest jars.json sent in it (targeted review of 78a4d93, finding 1).
    #[test]
    fn a_burst_keeps_the_newest_jar_write_whatever_comes_after() {
        let mut seed: u64 = 0x5a7e_b0b5;
        let mut rnd = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n.max(1)
        };
        for _ in 0..500 {
            let mut version = 0;
            let mut burst = vec![];
            let mut newest = None;
            for i in 0..(1 + rnd(8)) {
                let jars = (rnd(3) == 0).then(|| {
                    version += 1;
                    let map = lointain_core::JarMap { spaces: vec![(format!("v{version}"), version)], ..Default::default() };
                    (std::path::PathBuf::from("/p"), map, version)
                });
                if jars.is_some() {
                    newest = jars.clone();
                }
                burst.push((i, jars));
            }
            let last = burst.last().unwrap().0;
            let (s, jars) = super::coalesce(burst);
            assert_eq!(s, last, "the last session");
            assert_eq!(jars.map(|j| j.2), newest.map(|j| j.2), "the newest jars.json of the burst");
        }
    }

    /// What changed just before quit is on disk when the process ends: a folder deleted from the
    /// shelf must not come back at the next start.
    #[test]
    fn a_flush_writes_the_last_save_at_once() {
        let dir = std::env::temp_dir().join(format!("lointain-flush-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let saver = super::Saver::new(&dir);
        let mut b = lointain_core::Browser::first_run(&[]);
        for n in 0..5 {
            let id = b.spaces[0].id;
            b.rename_space(id, &format!("Space {n}")).unwrap();
            saver.save(lointain_core::session::save(&b));
            saver.flush();
            let on_disk = read_session(&dir).unwrap().expect("a session");
            assert_eq!(on_disk.spaces[0].name, format!("Space {n}"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_retired_theme_key_sets_a_one_time_notice() {
        let dir = std::env::temp_dir().join(format!("lointain-retired-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), "theme = \"paper\"\n").unwrap();
        let loaded = super::load(&dir);
        assert!(loaded.config_ok);
        assert!(loaded.notice.as_deref().is_some_and(|n| n.contains("palette button")), "{:?}", loaded.notice);
        let second = super::load(&dir);
        assert!(second.notice.is_none(), "shown only once per config folder: {:?}", second.notice);

        let _ = std::fs::remove_file(dir.join(".theme-notice-shown"));
        std::fs::write(dir.join("config.toml"), "# theme = \"paper\"\n[private]\nlook = \"theme\"\n").unwrap();
        let loaded = super::load(&dir);
        assert!(loaded.config_ok);
        assert!(loaded.notice.is_none(), "comments and table keys do not trigger notice: {:?}", loaded.notice);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What Lointain writes while browsing is no config change: a visit must not reload the config.
    #[test]
    fn the_watcher_ignores_the_history_database() {
        let dir = std::env::temp_dir().join(format!("lointain-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let before = super::stamp(&dir);
        for f in ["history.db", "history.db-wal", "history.db-shm", "history.broken-1.db", "history-sweep.json", "session.json", "agent-pill.json", "agent-pill.json.tmp"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        assert_eq!(super::stamp(&dir), before);
        std::fs::write(dir.join("config.toml"), "").unwrap();
        assert_ne!(super::stamp(&dir), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_session_is_moved_aside_not_lost() {
        let dir = std::env::temp_dir().join(format!("lointain-session-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("session.json"), br#"{"spaces":[{"name":"Work","hue":1,"tabs":[{"url":"https://a.b""#).unwrap();
        let err = read_session(&dir).unwrap_err();
        assert!(err.contains("kept as session.broken-"), "{err}");
        assert!(!dir.join("session.json").exists());
        let kept: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("session.broken-")).collect();
        assert_eq!(kept.len(), 1);
        assert!(std::fs::read_to_string(kept[0].path()).unwrap().contains("https://a.b"));
        // Missing fields are not an error: an older or newer file still restores what it has.
        std::fs::write(dir.join("session.json"), br#"{"spaces":[{"name":"Work"}]}"#).unwrap();
        assert_eq!(read_session(&dir).unwrap().unwrap().spaces[0].name, "Work");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extension_stamp_detects_new_unpacked_store_extension_before_prefs_flush() {
        let dir = std::env::temp_dir().join(format!("lointain-ext-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ext_root = dir.join("Profile/Default/Extensions");
        std::fs::create_dir_all(&ext_root).unwrap();

        let before = super::extension_prefs_stamp(&dir);
        let ver_dir = ext_root.join("fjoaledfpmneenckfbpdfhkmimnjocfa/6.5.0_0");
        std::fs::create_dir_all(&ver_dir).unwrap();
        std::fs::write(ver_dir.join("manifest.json"), r#"{"name":"NordVPN"}"#).unwrap();

        let after = super::extension_prefs_stamp(&dir);
        assert_ne!(before, after, "stamp must change immediately when a new extension unpacks");

        // Temp unpack directory is ignored.
        let temp_dir = ext_root.join("Temp/scoped_dir");
        std::fs::create_dir_all(&temp_dir).unwrap();
        std::fs::write(temp_dir.join("manifest.json"), r#"{"name":"Partial"}"#).unwrap();
        let with_temp = super::extension_prefs_stamp(&dir);
        assert!(with_temp.iter().all(|(p, _, _)| !p.to_string_lossy().contains("/Temp")));

        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Keeps a site's icon as `favicons/<host>.rgba`: width and height (u32, little endian), then
/// the pixels. Small (a 32x32 icon is 4 KB) and read once at start.
pub fn save_icon(dir: &Path, host: &str, w: u32, h: u32, rgba: &[u8]) {
    if host.contains(['/', '\\']) || host.starts_with('.') {
        return;
    }
    let d = dir.join("favicons");
    let _ = std::fs::create_dir_all(&d);
    let mut bytes = Vec::with_capacity(8 + rgba.len());
    bytes.extend_from_slice(&w.to_le_bytes());
    bytes.extend_from_slice(&h.to_le_bytes());
    bytes.extend_from_slice(rgba);
    let _ = std::fs::write(d.join(format!("{host}.rgba")), bytes);
}

/// Maximum number of additional (non-open) host favicons preloaded into memory at startup.
const MAX_EXTRA_HOST_ICONS: usize = 128;

/// Kept site icons, by host. Always loads every host present in `priority_hosts` (open/kept tabs),
/// then up to [`MAX_EXTRA_HOST_ICONS`] most-recently-modified other hosts so years of browsing
/// history do not bloat startup RAM while active/sleeping/pinned tabs never lose their icon.
pub fn load_icons_for(dir: &Path, priority_hosts: &std::collections::HashSet<String>) -> std::collections::HashMap<String, rune::Pixels> {
    let mut out = std::collections::HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir.join("favicons")) else { return out };
    let mut priority = Vec::new();
    let mut others = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        let Some(host) = p.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
        if priority_hosts.contains(&host) {
            priority.push((host, p));
        } else {
            let mtime = e.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
            others.push((mtime, host, p));
        }
    }
    others.sort_by(|a, b| b.0.cmp(&a.0));
    for (host, p) in priority.into_iter().chain(others.into_iter().take(MAX_EXTRA_HOST_ICONS).map(|(_, h, p)| (h, p))) {
        let Ok(b) = std::fs::read(&p) else { continue };
        if b.len() < 8 {
            continue;
        }
        let w = u32::from_le_bytes(b[0..4].try_into().unwrap());
        let h = u32::from_le_bytes(b[4..8].try_into().unwrap());
        if w == 0 || h == 0 || w > 512 || h > 512 || b.len() != 8 + (w * h * 4) as usize {
            continue;
        }
        out.insert(host, rune::Pixels::from_rgba(w, h, b[8..].to_vec()));
    }
    out
}

/// Every kept site icon, by host (prioritizing none, bounded by most-recently-modified).
pub fn load_icons(dir: &Path) -> std::collections::HashMap<String, rune::Pixels> {
    load_icons_for(dir, &std::collections::HashSet::new())
}

/// Deletes any `favicons/<host>.rgba` whose lowercased host is not in `keep`. Called off the UI
/// thread once cleared or expired history can no longer be undone, so cleared sites leave no file
/// names behind on disk.
pub fn prune_icons(dir: &Path, keep: &std::collections::HashSet<String>) {
    let Ok(entries) = std::fs::read_dir(dir.join("favicons")) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|ext| ext != "rgba") {
            continue;
        }
        let Some(host) = p.file_stem().and_then(|s| s.to_str()) else { continue };
        if !keep.contains(&host.to_ascii_lowercase()) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

#[cfg(test)]
mod agent_place_tests {
    use super::*;
    use lointain_core::agent_place::{Across, Down, Place};

    #[test]
    fn the_agents_pill_is_where_it_was_left_and_a_broken_file_is_nowhere() {
        let dir = std::env::temp_dir().join(format!("lointain-agent-place-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read_agent_place(&dir), None);
        let place = Place { across: Across::Right, x: 28.5, down: Down::Top, y: 84.0 };
        save_agent_place(&dir, place);
        assert_eq!(read_agent_place(&dir), Some(place));
        for broken in ["", "{}", r#"{"across":"up","x":1,"down":"top","y":2}"#, r#"{"across":"left","x":null,"down":"top","y":2}"#] {
            std::fs::write(dir.join("agent-pill.json"), broken).unwrap();
            assert_eq!(read_agent_place(&dir), None, "{broken}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prune_icons_deletes_only_unreferenced_rgba_files() {
        let dir = std::env::temp_dir().join(format!("lointain-prune-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Missing favicons folder is a harmless no-op.
        prune_icons(&dir, &std::collections::HashSet::new());

        let px = [255u8; 4];
        save_icon(&dir, "keep.example", 1, 1, &px);
        save_icon(&dir, "MixedCase.Example", 1, 1, &px);
        save_icon(&dir, "gone.example", 1, 1, &px);
        std::fs::write(dir.join("favicons/notes.txt"), "not an icon").unwrap();

        let keep: std::collections::HashSet<String> = ["keep.example".into(), "mixedcase.example".into()].into_iter().collect();
        prune_icons(&dir, &keep);

        assert!(dir.join("favicons/keep.example.rgba").exists());
        assert!(dir.join("favicons/MixedCase.Example.rgba").exists());
        assert!(!dir.join("favicons/gone.example.rgba").exists());
        assert!(dir.join("favicons/notes.txt").exists(), "non-.rgba files are left alone");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
