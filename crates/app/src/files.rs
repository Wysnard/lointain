//! The config folder (`~/Library/Application Support/Lointain`), first-run defaults, a watcher
//! thread for live reload, and session saving. No file I/O happens on the UI thread's frames:
//! reads happen on load and reload, writes on a background thread.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use lointain_core::config::{self, Config};
use lointain_core::session::Saved;

// ---- Config folder, defaults & loading ---------------------------------------------------------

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

/// Persists the copy-shortcut learned marker atomically (no URL stored).
/// Call via [`Saver::save_copy_hint_learned`] off the UI thread when a saver is active.
pub fn save_copy_hint_learned(dir: &Path) {
    if dir.as_os_str() == "/nonexistent" || !dir.is_dir() {
        return;
    }
    let file = dir.join(COPY_HINT_LEARNED_FILE);
    let tmp = file.with_extension("tmp");
    if std::fs::write(&tmp, "1\n").is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
}

/// The window's place from the last run (`window.json`), if there is one.
pub fn read_window(dir: &Path) -> Option<lointain_core::window::Saved> {
    serde_json::from_slice(&std::fs::read(dir.join("window.json")).ok()?).ok()
}

/// Keeps the window's place (`window.json`) atomically.
/// Call via [`Saver::save_window`] off the UI thread so writes stay ordered and never race.
pub fn save_window(dir: &Path, w: lointain_core::window::Saved) {
    let file = dir.join("window.json");
    if let Ok(json) = serde_json::to_vec(&w) {
        let tmp = file.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
    }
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

const README: &str = "# Lointain config\n\nOpen Settings inside Lointain with ⌘, (or `lointain://settings`) to edit appearance, search, startup, downloads, keyboard shortcuts, and extensions. Passwords, cookies, and site permissions live in Chromium settings (`chrome://settings`).\n\n- `config.toml`: settings (transparency, search engine, extensions, spaces).\n- `keys.toml`: keyboard shortcuts. Rebind or unbind any of them.\n- `mods/*.luau`: scripts that add commands to the command bar.\n- `extensions/`: put unpacked Chrome extensions here and list them in config.toml.\n\nEvery file reloads live when saved, except `extensions` and launch-only settings (`[sidebar] visible`, `restore_session`, `spaces`), which apply at the next launch. The full reference is in the project's README.md.\n";

pub struct Loaded {
    pub config: Config,
    /// What went wrong reading the files, shown as a notice. The previous good values stay.
    pub problems: Vec<String>,
    /// A one-time informational notice on startup (e.g. retired config keys).
    pub notice: Option<String>,
    /// False when config.toml failed to read or parse and `config` is the defaults.
    pub config_ok: bool,
    /// True when config.toml does not exist on disk (`NotFound`).
    pub config_missing: bool,
    /// Keys whose values in `config.toml` were refused by per-key validation (so their live values
    /// are only fallbacks, not what is on disk).
    pub rejected_keys: Vec<&'static str>,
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

/// Reads config.toml, validating and canonicalizing every key against `Config::default()`.
pub fn load(dir: &Path) -> Loaded {
    load_with_fallback(dir, &Config::default())
}

/// Reads config.toml, validating and canonicalizing every key using the same rules as Settings
/// and the command bar. Any single invalid key keeps its value from `fallback` and records a
/// problem without discarding the rest of the file.
pub fn load_with_fallback(dir: &Path, fallback: &Config) -> Loaded {
    let mut problems = vec![];
    let mut rejected_keys = vec![];
    let mut notice = None;
    let mut config_ok = true;
    let mut config_missing = false;
    let config = match std::fs::read_to_string(dir.join("config.toml")) {
        Ok(src) => match Config::parse(&src) {
            Ok(cfg) => {
                // Validate and canonicalize every key with the same rules as Settings and the
                // command bar. A custom download folder that does not exist yet is accepted from
                // the file (Chromium's `downloads_dir()` creates it on the first download); empty
                // folders and malformed `~` forms are still refused by `validate_loaded_config`.
                let validated = lointain_core::settings_events::validate_loaded_config(
                    cfg,
                    fallback,
                    &mut problems,
                    &mut rejected_keys,
                );
                let marker = dir.join(".theme-notice-shown");
                if has_retired_theme_key(&src) && !marker.exists() {
                    notice = Some("Themes are gone. Give each Space its own colour in its menu: click its name in the sidebar.".into());
                    let _ = std::fs::write(&marker, "");
                }
                validated
            }
            Err(e) => {
                problems.push(format!("config.toml: {e}"));
                config_ok = false;
                fallback.clone()
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            config_missing = true;
            fallback.clone()
        }
        Err(e) => {
            problems.push(format!("config.toml: {e}"));
            config_ok = false;
            fallback.clone()
        }
    };
    Loaded { config, problems, notice, config_ok, config_missing, rejected_keys }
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

/// Whether downloads can go to `folder`, or why not: one answer for Settings, the bar and the CLI.
pub fn check_folder(dir: &Path, folder: &str) -> Result<(), &'static str> {
    let path = resolve(dir, folder);
    if path.is_dir() {
        Ok(())
    } else if path.exists() {
        Err("That is a file, not a folder.")
    } else {
        Err("That folder does not exist.")
    }
}

// ---- File & extension watcher ------------------------------------------------------------------

/// Startup baseline handed to the watcher thread so it can scan extension prefs, manifests,
/// and PNG icons off the main thread and suppress wakeups when non-extension Chromium prefs change.
#[derive(Default)]
pub struct ExtensionWatch {
    pub unpacked: Vec<PathBuf>,
    pub initial_extensions: Vec<crate::extensions::Extension>,
    pub initial_access: std::collections::HashMap<String, crate::ext_manager::ExtensionAccess>,
    pub initial_icons: std::collections::HashMap<String, rune::Pixels>,
}

/// Keeps the file watcher alive until dropped, then stops the OS watcher and joins its worker
/// thread cleanly.
pub struct WatchGuard {
    tx: Option<mpsc::Sender<WatchMsg>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for WatchGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(WatchMsg::Stop);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Which config files changed on disk, emitted by [`watch`] so a `config.toml` write never
/// re-reads `keys.toml` or reloads `mods/`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FileChanges {
    pub config: bool,
    pub keys: bool,
    pub mods: bool,
}

impl FileChanges {
    pub fn any(self) -> bool {
        self.config || self.keys || self.mods
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct WatchSignal {
    sync_watches: bool,
    check_config: bool,
    check_keys: bool,
    check_mods: bool,
    check_ext: bool,
}

impl WatchSignal {
    const ALL: Self = Self { sync_watches: true, check_config: true, check_keys: true, check_mods: true, check_ext: true };

    fn any(self) -> bool {
        self.sync_watches || self.check_config || self.check_keys || self.check_mods || self.check_ext
    }

    fn merge(&mut self, other: Self) {
        self.sync_watches |= other.sync_watches;
        self.check_config |= other.check_config;
        self.check_keys |= other.check_keys;
        self.check_mods |= other.check_mods;
        self.check_ext |= other.check_ext;
    }
}

enum WatchMsg {
    Signal(WatchSignal),
    Stop,
}

#[derive(Clone)]
struct WatchRoots {
    dir: PathBuf,
    mods: PathBuf,
    profile: PathBuf,
    default: PathBuf,
    extensions: PathBuf,
}

impl WatchRoots {
    fn new(dir: PathBuf) -> Self {
        let mods = dir.join("mods");
        let profile = dir.join("Profile");
        let default = profile.join("Default");
        let extensions = default.join("Extensions");
        Self { dir, mods, profile, default, extensions }
    }

    fn targets(&self) -> [(&Path, rune_fs_watch::RecursiveMode); 5] {
        use rune_fs_watch::RecursiveMode::{NonRecursive, Recursive};
        [
            (&self.dir, NonRecursive),
            (&self.mods, NonRecursive),
            (&self.profile, NonRecursive),
            (&self.default, NonRecursive),
            (&self.extensions, Recursive),
        ]
    }
}

/// Lexically normalizes a path to match `rune-fs-watch`'s event path roots.
fn normalize_watch_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    let mut has_cur_dir = false;
    for component in path.components() {
        if component == std::path::Component::CurDir {
            has_cur_dir = true;
        } else {
            normalized.push(component);
        }
    }
    if normalized.as_os_str().is_empty() {
        if has_cur_dir { PathBuf::from(".") } else { path.to_path_buf() }
    } else {
        normalized
    }
}

#[cfg(unix)]
fn dir_identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    meta.is_dir().then_some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn dir_identity(path: &Path) -> Option<(u64, u64)> {
    std::fs::metadata(path).ok()?.is_dir().then_some((0, 0))
}

#[cfg(unix)]
fn file_inode(meta: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.ino()
}

#[cfg(not(unix))]
fn file_inode(_meta: &std::fs::Metadata) -> u64 {
    0
}

struct WatchSet {
    roots: WatchRoots,
    registered: [Option<(u64, u64)>; 5],
}

impl WatchSet {
    fn new(roots: WatchRoots) -> Self {
        Self { roots, registered: [None; 5] }
    }

    /// Registers watches on every target directory that exists (or whose inode changed after
    /// replacement) and unwatches directories that disappeared.
    fn sync(&mut self, watcher: &mut rune_fs_watch::Watcher) {
        let targets = self.roots.targets();
        for (slot, (target, mode)) in self.registered.iter_mut().zip(targets) {
            match dir_identity(target) {
                Some(id) if *slot != Some(id) => {
                    if watcher.watch(target, mode).is_ok() {
                        *slot = Some(id);
                    }
                }
                None if slot.is_some() => {
                    let _ = watcher.unwatch(target);
                    *slot = None;
                }
                _ => {}
            }
        }
    }
}

fn is_own_file(name: &std::ffi::OsStr) -> bool {
    let n = name.to_string_lossy();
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
}

fn classify_event(roots: &WatchRoots, event: &rune_fs_watch::WatchEvent) -> WatchSignal {
    if event.need_rescan() {
        return WatchSignal::ALL;
    }
    let mut sig = WatchSignal::default();
    for path in &event.paths {
        if path == &roots.dir {
            sig.merge(WatchSignal::ALL);
            continue;
        }
        if path == &roots.mods {
            sig.sync_watches = true;
            sig.check_mods = true;
            continue;
        }
        if path == &roots.profile || path == &roots.default || path == &roots.extensions {
            sig.sync_watches = true;
            sig.check_ext = true;
            continue;
        }
        let parent = path.parent();
        let name = path.file_name();
        if parent == Some(roots.dir.as_path()) {
            let Some(name) = name else { continue };
            let n = name.to_string_lossy();
            if n == "config.toml" || n == "config.toml.tmp" {
                sig.check_config = true;
            } else if n == "keys.toml" || n == "keys.toml.tmp" {
                sig.check_keys = true;
            }
        } else if parent == Some(roots.mods.as_path()) {
            if name.is_some_and(|n| !is_own_file(n)) {
                sig.check_mods = true;
            }
        } else if parent == Some(roots.default.as_path()) {
            if name == Some(std::ffi::OsStr::new("Preferences"))
                || name == Some(std::ffi::OsStr::new("Secure Preferences"))
            {
                sig.check_ext = true;
            }
        } else if let Ok(rel) = path.strip_prefix(&roots.extensions) {
            let is_temp = matches!(
                rel.components().next(),
                Some(std::path::Component::Normal(first)) if first.to_string_lossy().eq_ignore_ascii_case("temp")
            );
            if !is_temp {
                sig.check_ext = true;
            }
        }
    }
    sig
}

#[allow(clippy::too_many_arguments)]
fn maybe_notify_extensions(
    dir: &Path,
    profile_dir: &Path,
    unpacked: &[PathBuf],
    last_ext: &mut Vec<FileStamp>,
    last_extensions: &mut Vec<crate::extensions::Extension>,
    last_access: &mut std::collections::HashMap<String, crate::ext_manager::ExtensionAccess>,
    icon_cache: &mut crate::extensions::IconCache,
    extensions_changed: &impl Fn(crate::extensions::DiskSnapshot),
) {
    let now_ext = extension_prefs_stamp(dir);
    if now_ext != *last_ext {
        *last_ext = now_ext;
        let scan = crate::extensions::scan_disk_without_icons(unpacked, profile_dir);
        if scan.extensions == *last_extensions && scan.access == *last_access {
            return;
        }
        let icons = icon_cache.load(&scan.extensions);
        *last_extensions = scan.extensions.clone();
        *last_access = scan.access.clone();
        extensions_changed(crate::extensions::DiskSnapshot {
            extensions: scan.extensions,
            access: scan.access,
            icons,
            config_ids: scan.config_ids,
        });
    }
}

/// Watches the config folder and Chromium's extension preferences using the OS's event-driven
/// watcher (`FSEvents` on macOS, `inotify` on Linux via `rune-fs-watch`), calling `changed` with
/// which of `config.toml`, `keys.toml`, or `mods/` actually changed, and `extensions_changed`
/// with a pre-scanned [`crate::extensions::DiskSnapshot`] only when extension metadata or site
/// access actually changed (skipping non-extension Chromium `Preferences` writes and decoding PNG
/// icons off the main thread). Falls back to 400 ms polling only if OS watcher setup fails.
pub fn watch(
    dir: PathBuf,
    ext_watch: ExtensionWatch,
    changed: impl Fn(FileChanges) + Send + 'static,
    extensions_changed: impl Fn(crate::extensions::DiskSnapshot) + Send + 'static,
) -> WatchGuard {
    let dir = normalize_watch_path(&dir);
    let profile_dir = dir.join("Profile");
    let roots = WatchRoots::new(dir.clone());
    let (tx, rx) = mpsc::channel::<WatchMsg>();
    let cb_tx = tx.clone();
    let cb_roots = roots.clone();

    let watcher = rune_fs_watch::Watcher::new(move |res| {
        let sig = match res {
            Ok(event) => classify_event(&cb_roots, &event),
            Err(_) => WatchSignal::ALL,
        };
        if sig.any() {
            let _ = cb_tx.send(WatchMsg::Signal(sig));
        }
    });

    let unpacked = ext_watch.unpacked;
    let mut last_extensions = ext_watch.initial_extensions;
    let mut last_access = ext_watch.initial_access;
    let mut icon_cache = crate::extensions::IconCache::seeded(&last_extensions, &ext_watch.initial_icons);

    match watcher {
        Ok(mut watcher) => {
            let mut watch_set = WatchSet::new(roots);
            watch_set.sync(&mut watcher);
            let mut last_cfg = file_stamp(&dir.join("config.toml"));
            let mut last_keys = file_stamp(&dir.join("keys.toml"));
            let mut last_mods = mods_stamp(&dir);
            let mut last_ext = extension_prefs_stamp(&dir);
            let thread = std::thread::Builder::new()
                .name("lointain-watch".into())
                .spawn(move || {
                    while let Ok(msg) = rx.recv() {
                        let mut sig = WatchSignal::default();
                        let mut stop = false;
                        let mut absorb = |m: WatchMsg| match m {
                            WatchMsg::Signal(s) => sig.merge(s),
                            WatchMsg::Stop => stop = true,
                        };
                        absorb(msg);
                        while let Ok(more) = rx.try_recv() {
                            absorb(more);
                        }
                        if stop {
                            break;
                        }
                        if sig.sync_watches {
                            watch_set.sync(&mut watcher);
                        }
                        let mut delta = FileChanges::default();
                        if sig.check_config {
                            let now = file_stamp(&dir.join("config.toml"));
                            if now != last_cfg {
                                last_cfg = now;
                                delta.config = true;
                            }
                        }
                        if sig.check_keys {
                            let now = file_stamp(&dir.join("keys.toml"));
                            if now != last_keys {
                                last_keys = now;
                                delta.keys = true;
                            }
                        }
                        if sig.check_mods {
                            let now = mods_stamp(&dir);
                            if now != last_mods {
                                last_mods = now;
                                delta.mods = true;
                            }
                        }
                        if delta.any() {
                            changed(delta);
                        }
                        if sig.check_ext {
                            maybe_notify_extensions(
                                &dir,
                                &profile_dir,
                                &unpacked,
                                &mut last_ext,
                                &mut last_extensions,
                                &mut last_access,
                                &mut icon_cache,
                                &extensions_changed,
                            );
                        }
                    }
                    drop(watcher);
                })
                .expect("watch thread");
            WatchGuard { tx: Some(tx), thread: Some(thread) }
        }
        Err(_) => {
            let mut last_cfg = file_stamp(&dir.join("config.toml"));
            let mut last_keys = file_stamp(&dir.join("keys.toml"));
            let mut last_mods = mods_stamp(&dir);
            let mut last_ext = extension_prefs_stamp(&dir);
            let thread = std::thread::Builder::new()
                .name("lointain-watch".into())
                .spawn(move || {
                    loop {
                        match rx.recv_timeout(Duration::from_millis(400)) {
                            Ok(WatchMsg::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            Ok(WatchMsg::Signal(_)) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                        }
                        let mut delta = FileChanges::default();
                        let now_cfg = file_stamp(&dir.join("config.toml"));
                        if now_cfg != last_cfg {
                            last_cfg = now_cfg;
                            delta.config = true;
                        }
                        let now_keys = file_stamp(&dir.join("keys.toml"));
                        if now_keys != last_keys {
                            last_keys = now_keys;
                            delta.keys = true;
                        }
                        let now_mods = mods_stamp(&dir);
                        if now_mods != last_mods {
                            last_mods = now_mods;
                            delta.mods = true;
                        }
                        if delta.any() {
                            changed(delta);
                        }
                        maybe_notify_extensions(
                            &dir,
                            &profile_dir,
                            &unpacked,
                            &mut last_ext,
                            &mut last_extensions,
                            &mut last_access,
                            &mut icon_cache,
                            &extensions_changed,
                        );
                    }
                })
                .expect("watch thread");
            WatchGuard { tx: Some(tx), thread: Some(thread) }
        }
    }
}

type FileStamp = (PathBuf, SystemTime, u64, u64);

fn extension_prefs_stamp(dir: &Path) -> Vec<FileStamp> {
    let default_dir = dir.join("Profile").join("Default");
    let mut out = vec![];
    let push_meta = |out: &mut Vec<FileStamp>, p: PathBuf| {
        if let Ok(meta) = std::fs::metadata(&p)
            && let Ok(m) = meta.modified()
        {
            out.push((p, m, meta.len(), file_inode(&meta)));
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

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let m = meta.modified().ok()?;
    Some((path.to_path_buf(), m, meta.len(), file_inode(&meta)))
}

fn mods_stamp(dir: &Path) -> Vec<FileStamp> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(dir.join("mods")) {
        for e in rd.flatten() {
            let p = e.path();
            let ours = p.file_name().is_some_and(is_own_file);
            if p.is_file()
                && !ours
                && let Ok(meta) = std::fs::metadata(&p)
                && let Ok(m) = meta.modified()
            {
                out.push((p, m, meta.len(), file_inode(&meta)));
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
fn stamp(dir: &Path) -> Vec<FileStamp> {
    let mut out = mods_stamp(dir);
    for name in ["config.toml", "keys.toml"] {
        if let Some(s) = file_stamp(&dir.join(name)) {
            out.push(s);
        }
    }
    out.sort();
    out
}

// ---- Background session & state saver ----------------------------------------------------------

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
    Window(lointain_core::window::Saved),
    AgentPlace(lointain_core::agent_place::Place),
    CopyHintLearned,
    Icon { host: String, w: u32, h: u32, rgba: std::sync::Arc<[u8]> },
    /// Write what is waiting now, then answer.
    Flush(mpsc::Sender<()>),
}

#[derive(Default)]
struct Pending {
    sessions: Vec<Save>,
    window: Option<lointain_core::window::Saved>,
    agent_place: Option<lointain_core::agent_place::Place>,
    copy_hint_learned: bool,
    icons: std::collections::HashMap<String, (u32, u32, std::sync::Arc<[u8]>)>,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.sessions.is_empty()
            && self.window.is_none()
            && self.agent_place.is_none()
            && !self.copy_hint_learned
            && self.icons.is_empty()
    }
}

/// The shortest time between two writes of the session.
const SAVE_EVERY: Duration = Duration::from_millis(500);

pub struct Saver {
    tx: mpsc::Sender<SaverMsg>,
}

impl Saver {
    pub fn new(dir: &Path) -> Saver {
        let (tx, rx) = mpsc::channel::<SaverMsg>();
        let dir = dir.to_path_buf();
        let file = dir.join("session.json");
        let favicons_dir = dir.join("favicons");
        std::thread::Builder::new()
            .name("lointain-save".into())
            .spawn(move || {
                // Coalesce a burst on one ordered writer thread: the last session, the newest
                // jars.json of the burst, the latest window/agent-pill place, the copy-hint
                // marker, and the latest icon per host.
                let mut pending = Pending::default();
                let mut favicons_ready = false;
                let mut last_write: Option<std::time::Instant> = None;
                loop {
                    // The first write after a quiet time goes at once, the next ones together.
                    let wait = last_write.map_or(Duration::ZERO, |t| SAVE_EVERY.saturating_sub(t.elapsed()));
                    let msg = if pending.is_empty() { rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected) } else { rx.recv_timeout(wait) };
                    let (flushed, done) = match msg {
                        Ok(SaverMsg::Save(s)) => {
                            pending.sessions.push(*s);
                            continue;
                        }
                        Ok(SaverMsg::Window(w)) => {
                            pending.window = Some(w);
                            continue;
                        }
                        Ok(SaverMsg::AgentPlace(place)) => {
                            pending.agent_place = Some(place);
                            continue;
                        }
                        Ok(SaverMsg::CopyHintLearned) => {
                            pending.copy_hint_learned = true;
                            continue;
                        }
                        Ok(SaverMsg::Icon { host, w, h, rgba }) => {
                            pending.icons.insert(host, (w, h, rgba));
                            continue;
                        }
                        Ok(SaverMsg::Flush(answer)) => (Some(answer), false),
                        Err(mpsc::RecvTimeoutError::Timeout) => (None, false),
                        Err(mpsc::RecvTimeoutError::Disconnected) => (None, true),
                    };
                    if !pending.is_empty() {
                        write_pending(&dir, &file, &favicons_dir, &mut favicons_ready, std::mem::take(&mut pending));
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
    /// Keeps the window's place (`window.json`) on the ordered background writer thread.
    pub fn save_window(&self, w: lointain_core::window::Saved) {
        let _ = self.tx.send(SaverMsg::Window(w));
    }
    /// Keeps the agent pill's place (`agent-pill.json`) on the ordered background writer thread.
    pub fn save_agent_place(&self, place: lointain_core::agent_place::Place) {
        let _ = self.tx.send(SaverMsg::AgentPlace(place));
    }
    /// Persists the copy-shortcut learned marker on the ordered background writer thread.
    pub fn save_copy_hint_learned(&self) {
        let _ = self.tx.send(SaverMsg::CopyHintLearned);
    }
    /// Keeps a site's icon (`favicons/<host>.rgba`) on the ordered background writer thread.
    pub fn save_icon(&self, host: String, w: u32, h: u32, rgba: std::sync::Arc<[u8]>) {
        let _ = self.tx.send(SaverMsg::Icon { host, w, h, rgba });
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

fn write_pending(dir: &Path, session_file: &Path, favicons_dir: &Path, favicons_ready: &mut bool, pending: Pending) {
    if !pending.sessions.is_empty() {
        write_burst(session_file, pending.sessions);
    }
    if let Some(w) = pending.window {
        save_window(dir, w);
    }
    if let Some(place) = pending.agent_place {
        save_agent_place(dir, place);
    }
    if pending.copy_hint_learned {
        save_copy_hint_learned(dir);
    }
    if !pending.icons.is_empty() {
        if !*favicons_ready {
            let _ = std::fs::create_dir_all(favicons_dir);
            *favicons_ready = true;
        }
        for (host, (w, h, rgba)) in pending.icons {
            write_icon_in(favicons_dir, &host, w, h, &rgba);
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

// ---- Tests -------------------------------------------------------------------------------------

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
        assert!(loaded.notice.as_deref().is_some_and(|n| n.contains("click its name")), "{:?}", loaded.notice);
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
        assert!(with_temp.iter().all(|(p, _, _, _)| !p.to_string_lossy().contains("/Temp")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn classify_event_filters_own_files_and_profile_noise() {
        use rune_fs_watch::{EventKind, WatchEvent};

        let dir = std::path::PathBuf::from("/tmp/lointain-classify-test");
        let roots = super::WatchRoots::new(dir.clone());
        let ev = |p: std::path::PathBuf| WatchEvent::new(EventKind::Modify, vec![p]);

        for own in [
            "session.json",
            "session.json.tmp",
            "history.db",
            "history.db-wal",
            "history.db-shm",
            "history-sweep.json",
            "window.json",
            "last-run.json",
            "agent-pill.json",
            "agent-pill.json.tmp",
            "auth.json",
            ".theme-notice-shown",
            ".welcome-done",
            ".copy-shortcut-learned",
            ".copy-shortcut-learned.tmp",
        ] {
            assert!(!super::classify_event(&roots, &ev(dir.join(own))).any(), "own file should be ignored: {own}");
        }

        let cfg = super::classify_event(&roots, &ev(dir.join("config.toml")));
        assert!(cfg.check_config && !cfg.check_keys && !cfg.check_mods && !cfg.check_ext && !cfg.sync_watches);

        let keys_ev = super::classify_event(&roots, &ev(dir.join("keys.toml")));
        assert!(keys_ev.check_keys && !keys_ev.check_config && !keys_ev.check_mods && !keys_ev.check_ext && !keys_ev.sync_watches);

        let mod_ev = super::classify_event(&roots, &ev(dir.join("mods/hello.luau")));
        assert!(mod_ev.check_mods && !mod_ev.check_config && !mod_ev.check_keys && !mod_ev.check_ext && !mod_ev.sync_watches);

        for noise in ["Profile/Default/Cookies", "Profile/Default/History", "Profile/Default/Preferences.tmp"] {
            assert!(!super::classify_event(&roots, &ev(dir.join(noise))).any(), "profile noise should be ignored: {noise}");
        }

        for prefs in ["Profile/Default/Preferences", "Profile/Default/Secure Preferences"] {
            let sig = super::classify_event(&roots, &ev(dir.join(prefs)));
            assert!(sig.check_ext && !sig.check_config && !sig.sync_watches, "{prefs}");
        }

        assert!(
            !super::classify_event(&roots, &ev(dir.join("Profile/Default/Extensions/Temp/scoped_dir/manifest.json"))).any(),
            "Temp unpack dir must be ignored"
        );
        let unpacked = super::classify_event(&roots, &ev(dir.join("Profile/Default/Extensions/abcd/1.0_0/manifest.json")));
        assert!(unpacked.check_ext && !unpacked.check_config);

        assert_eq!(super::classify_event(&roots, &WatchEvent::rescan()), super::WatchSignal::ALL);
    }

    #[test]
    fn event_driven_watcher_handles_atomic_saves_late_extensions_and_ignores_own_files() {
        use std::time::Duration;

        let dir = std::env::temp_dir().join(format!("lointain-watch-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        super::ensure_defaults(&dir);

        let (cfg_tx, cfg_rx) = std::sync::mpsc::channel::<super::FileChanges>();
        let (ext_tx, ext_rx) = std::sync::mpsc::channel::<crate::extensions::DiskSnapshot>();
        let _guard = super::watch(
            dir.clone(),
            super::ExtensionWatch::default(),
            move |delta| {
                let _ = cfg_tx.send(delta);
            },
            move |snap| {
                let _ = ext_tx.send(snap);
            },
        );

        // Lointain's own writes must not trigger either callback.
        for own in ["session.json", "history.db-wal", "window.json", "agent-pill.json"] {
            std::fs::write(dir.join(own), "own").unwrap();
        }
        assert!(cfg_rx.recv_timeout(Duration::from_millis(120)).is_err(), "own files must not trigger config reload");
        assert!(ext_rx.recv_timeout(Duration::from_millis(50)).is_err(), "own files must not trigger ext reload");

        // Atomic rename-over save of config.toml triggers ONLY config (never keys or mods).
        let tmp = dir.join("config.toml.tmp");
        std::fs::write(&tmp, "# updated\n").unwrap();
        std::fs::rename(&tmp, dir.join("config.toml")).unwrap();
        let d = cfg_rx.recv_timeout(Duration::from_secs(2)).expect("atomic rename of config.toml must notify");
        assert_eq!(d, super::FileChanges { config: true, keys: false, mods: false });
        while cfg_rx.try_recv().is_ok() {}

        // Atomic rename-over save of keys.toml triggers ONLY keys (never config or mods).
        let ktmp = dir.join("keys.toml.tmp");
        std::fs::write(&ktmp, "# updated keys\n").unwrap();
        std::fs::rename(&ktmp, dir.join("keys.toml")).unwrap();
        let d = cfg_rx.recv_timeout(Duration::from_secs(2)).expect("atomic rename of keys.toml must notify");
        assert_eq!(d, super::FileChanges { config: false, keys: true, mods: false });
        while cfg_rx.try_recv().is_ok() {}

        // Creating a mod file under mods/ triggers ONLY mods (never config or keys).
        std::fs::write(dir.join("mods/extra.luau"), "-- mod\n").unwrap();
        let d = cfg_rx.recv_timeout(Duration::from_secs(2)).expect("new mod file must notify");
        assert_eq!(d, super::FileChanges { config: false, keys: false, mods: true });
        while cfg_rx.try_recv().is_ok() {}

        // Profile/Default did not exist at watcher startup: creating it and writing non-extension
        // Preferences must attach watches without waking the UI.
        let default_dir = dir.join("Profile/Default");
        std::fs::create_dir_all(&default_dir).unwrap();
        let ptmp = default_dir.join("Preferences.tmp");
        std::fs::write(&ptmp, r#"{"browser":{"check_default_browser":false}}"#).unwrap();
        std::fs::rename(&ptmp, default_dir.join("Preferences")).unwrap();
        assert!(ext_rx.recv_timeout(Duration::from_millis(120)).is_err(), "non-extension prefs write must be suppressed");
        while cfg_rx.try_recv().is_ok() {}

        // Unpacking a new Chrome Web Store extension when Extensions/ did not exist at startup.
        let ext_root = default_dir.join("Extensions");
        let v1 = ext_root.join("fjoaledfpmneenckfbpdfhkmimnjocfa/6.5.0_0");
        std::fs::create_dir_all(&v1).unwrap();
        std::fs::write(v1.join("manifest.json"), r#"{"name":"Ext 1","manifest_version":3}"#).unwrap();
        let snap = ext_rx.recv_timeout(Duration::from_secs(2)).expect("first unpacked extension must notify");
        assert!(snap.extensions.iter().any(|e| e.id == "fjoaledfpmneenckfbpdfhkmimnjocfa"));
        while ext_rx.try_recv().is_ok() {}

        // Atomic rename-over save of Preferences disabling that extension must notify.
        std::fs::write(&ptmp, r#"{"extensions":{"settings":{"fjoaledfpmneenckfbpdfhkmimnjocfa":{"state":0}}}}"#).unwrap();
        std::fs::rename(&ptmp, default_dir.join("Preferences")).unwrap();
        let snap = ext_rx.recv_timeout(Duration::from_secs(2)).expect("atomic rename of Preferences must notify");
        assert!(snap.extensions.iter().all(|e| e.id != "fjoaledfpmneenckfbpdfhkmimnjocfa"));
        while ext_rx.try_recv().is_ok() {}

        // Unpacking a second extension under the now-watched Extensions/ directory.
        let v2 = ext_root.join("gighmmpiobklfepjocnamgkkbiglidom/5.0.0_0");
        std::fs::create_dir_all(&v2).unwrap();
        std::fs::write(v2.join("manifest.json"), r#"{"name":"Ext 2","manifest_version":3}"#).unwrap();
        let snap = ext_rx.recv_timeout(Duration::from_secs(2)).expect("second unpacked extension must notify");
        assert!(snap.extensions.iter().any(|e| e.id == "gighmmpiobklfepjocnamgkkbiglidom"));
        assert!(cfg_rx.try_recv().is_err(), "extension activity must not trigger config reload");

        drop(_guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore]
    fn bench_watcher_metrics() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::{Duration, Instant};

        #[cfg(target_os = "macos")]
        fn rusage_sample() -> (u64, u64, u64, u64) {
            unsafe {
                let mut info: libc::rusage_info_v4 = std::mem::zeroed();
                let rc = libc::proc_pid_rusage(
                    libc::getpid(),
                    libc::RUSAGE_INFO_V4,
                    (&raw mut info).cast::<libc::rusage_info_t>(),
                );
                assert_eq!(rc, 0, "proc_pid_rusage failed");
                (info.ri_interrupt_wkups, info.ri_pkg_idle_wkups, info.ri_user_time, info.ri_system_time)
            }
        }
        #[cfg(not(target_os = "macos"))]
        fn rusage_sample() -> (u64, u64, u64, u64) {
            (0, 0, 0, 0)
        }

        let dir = std::env::temp_dir().join(format!("lointain-watch-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        super::ensure_defaults(&dir);
        let default_dir = dir.join("Profile/Default");
        let ext_root = default_dir.join("Extensions");
        std::fs::create_dir_all(&ext_root).unwrap();
        std::fs::write(default_dir.join("Preferences"), r#"{"v":0}"#).unwrap();
        std::fs::write(default_dir.join("Secure Preferences"), r#"{"v":0}"#).unwrap();
        for i in 0..8 {
            let vdir = ext_root.join(format!("ext{i:030}/1.0.{i}_0"));
            std::fs::create_dir_all(&vdir).unwrap();
            std::fs::write(vdir.join("manifest.json"), format!(r#"{{"name":"Ext {i}"}}"#)).unwrap();
        }

        let (cfg_tx, cfg_rx) = std::sync::mpsc::channel::<Instant>();
        let (ext_tx, ext_rx) = std::sync::mpsc::channel::<Instant>();
        let cfg_count = Arc::new(AtomicUsize::new(0));
        let ext_count = Arc::new(AtomicUsize::new(0));
        let c1 = Arc::clone(&cfg_count);
        let c2 = Arc::clone(&ext_count);

        let init_snap = crate::extensions::scan_disk(&[], &dir.join("Profile"));
        let ext_watch = super::ExtensionWatch {
            unpacked: vec![],
            initial_extensions: init_snap.extensions,
            initial_access: init_snap.access,
            initial_icons: init_snap.icons,
        };
        let _guard = super::watch(
            dir.clone(),
            ext_watch,
            move |_delta| {
                c1.fetch_add(1, Ordering::SeqCst);
                let _ = cfg_tx.send(Instant::now());
            },
            move |_snap| {
                c2.fetch_add(1, Ordering::SeqCst);
                let _ = ext_tx.send(Instant::now());
            },
        );

        // Let initial setup settle.
        std::thread::sleep(Duration::from_millis(600));
        while cfg_rx.try_recv().is_ok() {}
        while ext_rx.try_recv().is_ok() {}

        // 1. Measure idle wakeups & CPU over 4 seconds.
        let idle_secs = 4u64;
        let (w0, p0, u0, s0) = rusage_sample();
        std::thread::sleep(Duration::from_secs(idle_secs));
        let (w1, p1, u1, s1) = rusage_sample();
        let intr_wkups = w1.saturating_sub(w0);
        let pkg_wkups = p1.saturating_sub(p0);
        let user_us = u1.saturating_sub(u0) / 1_000;
        let sys_us = s1.saturating_sub(s0) / 1_000;
        println!(
            "IDLE ({idle_secs}s): interrupt_wkups={intr_wkups} ({:.2}/s) pkg_idle_wkups={pkg_wkups} user_us={user_us} sys_us={sys_us} total_cpu_us={}",
            intr_wkups as f64 / idle_secs as f64,
            user_us + sys_us
        );

        // 2. Measure reload latency: atomic rename of config.toml (8 trials).
        let mut cfg_latencies_ms = Vec::new();
        for i in 0..8 {
            std::thread::sleep(Duration::from_millis(50));
            let tmp = dir.join("config.toml.tmp");
            std::fs::write(&tmp, format!("# trial {i}\n")).unwrap();
            let t0 = Instant::now();
            std::fs::rename(&tmp, dir.join("config.toml")).unwrap();
            let t1 = cfg_rx.recv_timeout(Duration::from_secs(2)).expect("config reload");
            cfg_latencies_ms.push(t1.saturating_duration_since(t0).as_secs_f64() * 1000.0);
        }

        // 3. Measure reload latency: atomic rename of Profile/Default/Preferences (8 trials).
        let mut prefs_latencies_ms = Vec::new();
        for i in 0..8 {
            std::thread::sleep(Duration::from_millis(50));
            let tmp = default_dir.join("Preferences.tmp");
            let state = i % 2;
            std::fs::write(
                &tmp,
                format!(r#"{{"extensions":{{"settings":{{"ext{:030}":{{"state":{state}}}}}}}}}"#, 0),
            )
            .unwrap();
            let t0 = Instant::now();
            std::fs::rename(&tmp, default_dir.join("Preferences")).unwrap();
            let t1 = ext_rx.recv_timeout(Duration::from_secs(2)).expect("prefs reload");
            prefs_latencies_ms.push(t1.saturating_duration_since(t0).as_secs_f64() * 1000.0);
        }

        // 4. Measure reload latency: new unpacked extension manifest.json (4 trials).
        let mut unpack_latencies_ms = Vec::new();
        for i in 0..4 {
            std::thread::sleep(Duration::from_millis(50));
            let vdir = ext_root.join(format!("newext{i:026}/2.0.{i}_0"));
            std::fs::create_dir_all(&vdir).unwrap();
            let t0 = Instant::now();
            std::fs::write(vdir.join("manifest.json"), format!(r#"{{"name":"New {i}"}}"#)).unwrap();
            let t1 = ext_rx.recv_timeout(Duration::from_secs(2)).expect("unpack reload");
            unpack_latencies_ms.push(t1.saturating_duration_since(t0).as_secs_f64() * 1000.0);
            while ext_rx.try_recv().is_ok() {}
        }

        fn summarize(label: &str, v: &mut [f64]) {
            v.sort_by(|a, b| a.total_cmp(b));
            let med = v[v.len() / 2];
            let avg = v.iter().sum::<f64>() / v.len() as f64;
            println!("{label}: median={med:.2}ms mean={avg:.2}ms min={:.2}ms max={:.2}ms", v[0], v[v.len() - 1]);
        }
        summarize("LATENCY config_atomic_rename", &mut cfg_latencies_ms);
        summarize("LATENCY prefs_atomic_rename", &mut prefs_latencies_ms);
        summarize("LATENCY extension_unpack", &mut unpack_latencies_ms);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ---- Site favicons -----------------------------------------------------------------------------

/// Keeps a site's icon as `favicons/<host>.rgba`: width and height (u32, little endian), then
/// the pixels. Small (a 32x32 icon is 4 KB) and read once at start.
pub fn save_icon(dir: &Path, host: &str, w: u32, h: u32, rgba: &[u8]) {
    if host.contains(['/', '\\']) || host.starts_with('.') {
        return;
    }
    let d = dir.join("favicons");
    let _ = std::fs::create_dir_all(&d);
    write_icon_in(&d, host, w, h, rgba);
}

fn write_icon_in(favicons_dir: &Path, host: &str, w: u32, h: u32, rgba: &[u8]) {
    if host.contains(['/', '\\']) || host.starts_with('.') {
        return;
    }
    let mut bytes = Vec::with_capacity(8 + rgba.len());
    bytes.extend_from_slice(&w.to_le_bytes());
    bytes.extend_from_slice(&h.to_le_bytes());
    bytes.extend_from_slice(rgba);
    let file = favicons_dir.join(format!("{host}.rgba"));
    let tmp = favicons_dir.join(format!("{host}.rgba.tmp"));
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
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
        if p.extension().is_none_or(|ext| ext != "rgba") {
            continue;
        }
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

    #[test]
    fn saver_orders_and_coalesces_all_small_writes_and_flushes_cleanly() {
        let dir = std::env::temp_dir().join(format!("lointain-saver-small-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let saver = Saver::new(&dir);
        // Burst of 50 window saves: ordered on one thread, last one must always win.
        for i in 0..50 {
            saver.save_window(lointain_core::window::Saved::from_rect([100.0 + i as f64, 50.0, 1280.0, 800.0]));
        }
        // Burst of agent-pill places: last one must win.
        let p1 = Place { across: Across::Left, x: 10.0, down: Down::Top, y: 20.0 };
        let p2 = Place { across: Across::Right, x: 42.5, down: Down::Bottom, y: 99.0 };
        saver.save_agent_place(p1);
        saver.save_agent_place(p2);
        // Copy-hint learned marker.
        saver.save_copy_hint_learned();
        // Burst of icons for the same host (latest wins) plus a second host.
        let old_rgba: std::sync::Arc<[u8]> = std::sync::Arc::from(vec![0x11u8; 2 * 2 * 4]);
        let new_rgba: std::sync::Arc<[u8]> = std::sync::Arc::from(vec![0x22u8; 2 * 2 * 4]);
        let other_rgba: std::sync::Arc<[u8]> = std::sync::Arc::from(vec![0x33u8; 2 * 2 * 4]);
        saver.save_icon("example.com".into(), 2, 2, old_rgba);
        saver.save_icon("example.com".into(), 2, 2, new_rgba);
        saver.save_icon("other.example".into(), 2, 2, other_rgba);

        saver.flush();

        assert_eq!(read_window(&dir).map(|w| w.x), Some(149.0), "latest window place must win");
        assert!(!dir.join("window.json.tmp").exists(), "no temp file left behind");
        assert_eq!(read_agent_place(&dir), Some(p2), "latest agent place must win");
        assert!(read_copy_hint_learned(&dir), "copy-hint marker must be flushed");

        // Stray .tmp file in favicons/ must be ignored by load_icons.
        std::fs::write(dir.join("favicons/stray.example.rgba.tmp"), [0u8; 24]).unwrap();
        let icons = load_icons(&dir);
        assert_eq!(icons.len(), 2, "only real .rgba icons are loaded");
        assert_eq!(icons["example.com"].to_rgba().unwrap().2, vec![0x22u8; 16]);
        assert_eq!(icons["other.example"].to_rgba().unwrap().2, vec![0x33u8; 16]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn on_quit_flushes_pending_small_writes_and_final_window_frame() {
        let dir = std::env::temp_dir().join(format!("lointain-quit-flush-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut s = crate::state::State::demo();
        s.dir = dir.clone();
        s.saver = Some(Saver::new(&dir));
        let place = Place { across: Across::Right, x: 16.0, down: Down::Bottom, y: 24.0 };
        {
            let saver = s.saver.as_ref().unwrap();
            saver.save_window(lointain_core::window::Saved::from_rect([10.0, 20.0, 900.0, 600.0]));
            saver.save_agent_place(place);
            saver.save_copy_hint_learned();
            saver.save_icon("quit.example".into(), 1, 1, std::sync::Arc::from(vec![9, 8, 7, 255]));
        }
        *crate::LAST_FRAME.lock().unwrap() = Some([222.0, 111.0, 1400.0, 900.0]);
        let mut tx = rune::Tx::default();
        crate::on_quit(&mut s, &mut tx);
        *crate::LAST_FRAME.lock().unwrap() = None;

        let saved_win = read_window(&dir).expect("window.json written on quit");
        assert_eq!(saved_win.x, 222.0, "final quit frame must win over earlier save_window");
        assert_eq!(read_agent_place(&dir), Some(place));
        assert!(read_copy_hint_learned(&dir));
        assert!(load_icons(&dir).contains_key("quit.example"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unchanged_favicon_skips_disk_rewrite_and_changed_favicon_updates_disk() {
        let dir = std::env::temp_dir().join(format!("lointain-favicon-skip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut s = crate::state::State::demo();
        s.dir = dir.clone();
        s.saver = Some(Saver::new(&dir));
        let sp = s.b.active_space;
        let t1 = s.b.new_tab(sp, "https://icons.example/a").unwrap();
        let t2 = s.b.new_tab(sp, "https://icons.example/b").unwrap();
        let rgba1 = vec![0xAAu8; 4 * 4 * 4];
        let rgba2 = vec![0xBBu8; 4 * 4 * 4];
        let mut tx = rune::Tx::default();

        // 1. First delivery writes to disk and redraws.
        assert!(s.on_engine(lointain_engine::Event::FaviconRgba(t1.0, 4, 4, rgba1.clone()), &mut tx));
        s.saver.as_ref().unwrap().flush();
        let icon_path = dir.join("favicons/icons.example.rgba");
        assert!(icon_path.exists(), "first favicon must be written");

        // Remove the file on disk to prove the next unchanged delivery performs zero disk I/O.
        std::fs::remove_file(&icon_path).unwrap();

        // 2. Identical delivery on same tab: skips disk write AND skips redraw (returns false).
        assert!(!s.on_engine(lointain_engine::Event::FaviconRgba(t1.0, 4, 4, rgba1.clone()), &mut tx));
        // 3. Identical delivery on a second tab of the same host: still skips disk write, but returns true so tab 2 draws it.
        assert!(s.on_engine(lointain_engine::Event::FaviconRgba(t2.0, 4, 4, rgba1.clone()), &mut tx));
        s.saver.as_ref().unwrap().flush();
        assert!(!icon_path.exists(), "unchanged favicon must not rewrite disk");
        assert!(s.favicons.contains_key(&t2));

        // 4. Changed pixels for the same host: writes updated icon to disk.
        assert!(s.on_engine(lointain_engine::Event::FaviconRgba(t1.0, 4, 4, rgba2.clone()), &mut tx));
        s.saver.as_ref().unwrap().flush();
        assert!(icon_path.exists(), "changed favicon must be written");
        assert_eq!(load_icons(&dir)["icons.example"].to_rgba().unwrap().2, rgba2);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
