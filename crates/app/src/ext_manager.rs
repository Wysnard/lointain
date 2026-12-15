//! Extensions around Settings → Extensions: where every manager address leads, dock pinning,
//! popup presentation, and site access read from disk before Chromium answers.
//!
//! Settings → Extensions is Lointain's only extension manager: `chrome://extensions`,
//! `lointain://extensions` (with `?id=`), the bar, the dock's heading and the popup's site
//! access all open it ([`State::open_extensions_settings`]). Its rows are drawn by
//! `settings/extensions.rs`; its changes are made by Chromium through `ext_bridge`.
//!
//! Truthfulness contract:
//! - Until Chromium answers, site access is read from each extension's real `manifest.json`
//!   (`host_permissions`, MV2 host patterns in `permissions`, `content_scripts[].matches`,
//!   `activeTab`) combined with Chromium's profile `Secure Preferences` / `Preferences`
//!   (`withholding_permissions`, `active_permissions`, `runtime_granted_permissions`).
//! - Lointain never fabricates local-only permission toggles that Chromium does not enforce, and
//!   never broadens an extension's access beyond its declared manifest host permissions: the
//!   choices it offers are Chromium's own, and Chromium refuses any other.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lointain_core::config_edit::{TomlValue, save_config_key};
use lointain_engine::Command;
use rune::{Color, Cursor, El, TextEdit, col, el, icon, row, spacer, text};

use crate::ext_bridge::FolderPicker;
use crate::extensions::Extension;
use crate::icons;
use crate::look::{Look, color};
use crate::state::State;

/// Maximum number of explicitly pinned extension buttons shown beside the address before `+N`.
const MAX_PINNED_TOOLBAR: usize = 3;

/// Maximum number of auto-selected extension buttons when `sidebar.pinned_extensions` is unset.
const MAX_AUTO_TOOLBAR: usize = 2;

/// Host permission scope declared in an extension's `manifest.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum HostScope {
    /// Declares no host patterns (e.g. `activeTab` only or popup/options only).
    #[default]
    None,
    /// Declares only specific host match patterns (never all sites).
    SpecificSites(Vec<String>),
    /// Declares broad all-sites access (`<all_urls>`, `*://*/*`, or both `http://*/*` & `https://*/*`).
    AllSites,
}

/// Host permissions parsed from an extension's `manifest.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManifestAccess {
    pub active_tab: bool,
    pub declared_hosts: Vec<String>,
    pub scope: HostScope,
    pub version: Option<String>,
}

/// Runtime host permission state read from Chromium's `Secure Preferences` / `Preferences`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileAccess {
    pub withholding_permissions: Option<bool>,
    pub active_hosts: Vec<String>,
    pub runtime_granted_hosts: Vec<String>,
}

/// Combined manifest + Chromium profile access record for one extension.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtensionAccess {
    pub manifest: ManifestAccess,
    pub profile: Option<ProfileAccess>,
}

/// True effective site access for an extension, optionally evaluated against the active web site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SiteAccess {
    /// Extension declares neither host permissions nor `activeTab`.
    NoSiteAccess,
    /// Runs only when clicked (`activeTab` only, or Chromium is withholding host permissions with
    /// no matching grant for the current site).
    OnClick,
    /// Allowed on the current active web site (specific site grant or declared specific host).
    ThisSite { host: String },
    /// Allowed on specific sites (none matching the current site, or no active web site).
    SpecificSites { count: usize, hosts: Vec<String> },
    /// Broad host permissions are active in Chromium (not withheld).
    AllSites,
}

impl SiteAccess {
    /// Concise primary label matching the Air design vocabulary.
    pub fn label(&self) -> String {
        match self {
            SiteAccess::NoSiteAccess => "No site access".into(),
            SiteAccess::OnClick => "On click".into(),
            SiteAccess::ThisSite { .. } => "This site".into(),
            SiteAccess::SpecificSites { count: 1, .. } => "1 site".into(),
            SiteAccess::SpecificSites { count, .. } => format!("{count} sites"),
            SiteAccess::AllSites => "All sites".into(),
        }
    }

    /// Secondary detail line explaining the real Chromium state honestly.
    pub fn detail(&self) -> String {
        match self {
            SiteAccess::NoSiteAccess => "No site permissions requested".into(),
            SiteAccess::OnClick => "Runs only when you click the extension".into(),
            SiteAccess::ThisSite { host } => format!("Allowed on {host}"),
            SiteAccess::SpecificSites { hosts, .. } => {
                if let Some(first) = hosts.first() {
                    if hosts.len() == 1 {
                        format!("Allowed on {}", host_label_from_pattern(first))
                    } else {
                        format!("Allowed on {} + {} more", host_label_from_pattern(first), hosts.len() - 1)
                    }
                } else {
                    "Specific sites".into()
                }
            }
            SiteAccess::AllSites => "Allowed on all sites in Chromium".into(),
        }
    }
}

/// What Settings → Extensions has open, and site access read from disk.
#[derive(Clone, Default)]
pub struct ExtManagerState {
    /// True once the user explicitly unpinned the last pinned extension in this session,
    /// preventing automatic fallback from re-showing unpinned icons.
    pub pins_cleared: bool,
    /// Real manifest + Chromium profile access metadata keyed by extension id.
    pub access: HashMap<String, ExtensionAccess>,
    /// The web page on screen when Settings opened, so "this site" still means it there.
    pub active_site_hint: Option<String>,
    /// The extension whose details are open in Settings (a deep link's `?id=` opens it).
    pub expanded: Option<String>,
    /// The extension Chromium is asking the person about removing, in its own dialog.
    pub removing: Option<String>,
    /// Settings → Extensions shows the keyboard shortcuts (`chrome://extensions/shortcuts`).
    pub shortcuts: bool,
    /// The shortcut being recorded: (extension id, command name).
    pub recording_shortcut: Option<(String, String)>,
    /// "Add a site" in the open extension's site access.
    pub site_input: TextEdit,
}

// ---- Chromium manifest & profile inspection -----------------------------------------------------

/// True when the extension declares host permissions, so Chromium lets its site access be
/// chosen. Extensions without host permissions cannot be broadened.
pub fn can_manage_site_access(access: &ExtensionAccess) -> bool {
    access.manifest.scope != HostScope::None
}

/// Parses an extension's `manifest.json` for declared host permissions and `activeTab`.
pub fn inspect_manifest(dir: &Path) -> ManifestAccess {
    let Ok(text) = std::fs::read_to_string(dir.join("manifest.json")) else {
        return ManifestAccess::default();
    };
    let Ok(m) = serde_json::from_str::<serde_json::Value>(&text) else {
        return ManifestAccess::default();
    };
    inspect_manifest_json(&m)
}

/// Pure manifest JSON parser (tested directly without disk I/O).
pub fn inspect_manifest_json(m: &serde_json::Value) -> ManifestAccess {
    let mut active_tab = false;
    let mut hosts: Vec<String> = Vec::new();

    if let Some(perms) = m.get("permissions").and_then(|v| v.as_array()) {
        for p in perms.iter().filter_map(|v| v.as_str()) {
            if p == "activeTab" {
                active_tab = true;
            } else if is_host_pattern(p) {
                push_unique(&mut hosts, p);
            }
        }
    }
    if let Some(hp) = m.get("host_permissions").and_then(|v| v.as_array()) {
        for p in hp.iter().filter_map(|v| v.as_str()) {
            if is_host_pattern(p) {
                push_unique(&mut hosts, p);
            }
        }
    }
    if let Some(scripts) = m.get("content_scripts").and_then(|v| v.as_array()) {
        for cs in scripts {
            if let Some(matches) = cs.get("matches").and_then(|v| v.as_array()) {
                for p in matches.iter().filter_map(|v| v.as_str()) {
                    if is_host_pattern(p) {
                        push_unique(&mut hosts, p);
                    }
                }
            }
        }
    }

    let scope = classify_host_scope(&hosts);
    let version = m.get("version").and_then(|v| v.as_str()).map(str::to_string);
    ManifestAccess { active_tab, declared_hosts: hosts, scope, version }
}

/// Reads real Chromium permission settings (`withholding_permissions`, `active_permissions`,
/// `runtime_granted_permissions`) from `Profile/Default/Secure Preferences` and `Preferences`.
pub fn read_profile_access_map(profile_dir: &Path) -> HashMap<String, (ProfileAccess, Option<PathBuf>)> {
    let default_dir = profile_dir.join("Default");
    let ext_root = default_dir.join("Extensions");
    let mut out: HashMap<String, (ProfileAccess, Option<PathBuf>)> = HashMap::new();

    for prefs_name in ["Secure Preferences", "Preferences"] {
        let Ok(text) = std::fs::read_to_string(default_dir.join(prefs_name)) else { continue };
        let Ok(root) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        let Some(settings) = root.get("extensions").and_then(|e| e.get("settings")).and_then(|s| s.as_object()) else {
            continue;
        };
        for (id, entry) in settings {
            if out.contains_key(id) {
                continue;
            }
            let withholding = entry.get("withholding_permissions").and_then(|v| v.as_bool());
            let active_hosts = collect_perm_hosts(entry.get("active_permissions"));
            let runtime_granted_hosts = collect_perm_hosts(entry.get("runtime_granted_permissions"));
            let dir = entry
                .get("path")
                .and_then(|v| v.as_str())
                .filter(|p| !p.is_empty())
                .map(|p| {
                    let raw = Path::new(p);
                    if raw.is_absolute() { raw.to_path_buf() } else { ext_root.join(raw) }
                });
            out.insert(
                id.clone(),
                (
                    ProfileAccess {
                        withholding_permissions: withholding,
                        active_hosts,
                        runtime_granted_hosts,
                    },
                    dir,
                ),
            );
        }
    }
    out
}

/// Inspects real site-access metadata for every loaded extension using its manifest folder and
/// Chromium's profile preferences.
pub fn inspect_all(
    extensions: &[Extension],
    unpacked_dirs: &[PathBuf],
    profile_dir: &Path,
) -> HashMap<String, ExtensionAccess> {
    let profile_map = read_profile_access_map(profile_dir);
    let mut unpacked_by_id: HashMap<String, PathBuf> = HashMap::new();
    for dir in unpacked_dirs {
        let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
        let id = profile_map
            .iter()
            .find(|(_, (_, pp))| {
                pp.as_ref().is_some_and(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == canon)
            })
            .map(|(id, _)| id.clone())
            .unwrap_or_else(|| crate::extensions::unpacked_id(dir));
        unpacked_by_id.insert(id, dir.clone());
    }

    let mut out = HashMap::new();
    for e in extensions {
        let (profile, profile_dir_path) = match profile_map.get(&e.id) {
            Some((pa, p)) => (Some(pa.clone()), p.clone()),
            None => (None, None),
        };
        let manifest_dir = unpacked_by_id
            .get(&e.id)
            .cloned()
            .or(profile_dir_path)
            .or_else(|| e.icon.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)));
        let manifest = manifest_dir.as_deref().map(inspect_manifest).unwrap_or_default();
        out.insert(e.id.clone(), ExtensionAccess { manifest, profile });
    }
    out
}

/// Resolves the true effective Chromium site access for an extension given its manifest,
/// Chromium's profile state, and the current active web URL (if any).
///
/// Never broadens access beyond what the manifest declares.
pub fn resolve_site_access(access: &ExtensionAccess, active_url: Option<&str>) -> SiteAccess {
    let active_host = active_url.and_then(web_host);
    match &access.manifest.scope {
        HostScope::None => {
            if access.manifest.active_tab {
                SiteAccess::OnClick
            } else {
                SiteAccess::NoSiteAccess
            }
        }
        HostScope::SpecificSites(declared) => {
            let withheld = access.profile.as_ref().and_then(|p| p.withholding_permissions) == Some(true);
            let effective_hosts: &[String] = if withheld {
                access.profile.as_ref().map(|p| p.runtime_granted_hosts.as_slice()).unwrap_or(&[])
            } else {
                declared.as_slice()
            };
            if effective_hosts.is_empty() {
                return SiteAccess::OnClick;
            }
            if let (Some(u), Some(h)) = (active_url, active_host)
                && effective_hosts.iter().any(|p| pattern_matches_url(p, u))
            {
                return SiteAccess::ThisSite { host: h };
            }
            SiteAccess::SpecificSites {
                count: effective_hosts.len(),
                hosts: effective_hosts.to_vec(),
            }
        }
        HostScope::AllSites => {
            let withheld = access.profile.as_ref().and_then(|p| p.withholding_permissions) == Some(true);
            if !withheld {
                return SiteAccess::AllSites;
            }
            let granted = access
                .profile
                .as_ref()
                .map(|p| p.runtime_granted_hosts.as_slice())
                .unwrap_or(&[]);
            if let (Some(u), Some(h)) = (active_url, active_host)
                && granted.iter().any(|p| pattern_matches_url(p, u))
            {
                return SiteAccess::ThisSite { host: h };
            }
            if !granted.is_empty() {
                return SiteAccess::SpecificSites {
                    count: granted.len(),
                    hosts: granted.to_vec(),
                };
            }
            SiteAccess::OnClick
        }
    }
}

/// True when `pattern` is a Chromium host match pattern (rather than an API permission name).
fn is_host_pattern(p: &str) -> bool {
    p == "<all_urls>" || p.contains("://")
}

/// Classifies a set of declared host match patterns into `None`, `SpecificSites`, or `AllSites`.
fn classify_host_scope(hosts: &[String]) -> HostScope {
    if hosts.is_empty() {
        return HostScope::None;
    }
    let has_all = hosts.iter().any(|h| matches!(h.as_str(), "<all_urls>" | "*://*/*" | "*://*"));
    let has_http = hosts.iter().any(|h| matches!(h.as_str(), "http://*/*" | "http://*"));
    let has_https = hosts.iter().any(|h| matches!(h.as_str(), "https://*/*" | "https://*"));
    if has_all || (has_http && has_https) {
        HostScope::AllSites
    } else {
        HostScope::SpecificSites(hosts.to_vec())
    }
}

fn collect_perm_hosts(obj: Option<&serde_json::Value>) -> Vec<String> {
    let mut out = Vec::new();
    let Some(obj) = obj.and_then(|v| v.as_object()) else { return out };
    for key in ["explicit_hosts", "scriptable_hosts"] {
        if let Some(arr) = obj.get(key).and_then(|v| v.as_array()) {
            for h in arr.iter().filter_map(|v| v.as_str()) {
                if is_host_pattern(h) {
                    push_unique(&mut out, h);
                }
            }
        }
    }
    out
}

fn push_unique(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|x| x == item) {
        list.push(item.to_string());
    }
}

/// Extracts the lowercase hostname from an `http://` or `https://` URL.
pub fn web_host(u: &str) -> Option<String> {
    let t = u.trim();
    let rest = t
        .strip_prefix("https://")
        .or_else(|| t.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = host.split(':').next().unwrap_or(host).trim();
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Matches a Chromium host match pattern (`<all_urls>`, `*://*.example.com/*`, `https://a.com/*`)
/// against an `http(s)` URL.
pub fn pattern_matches_url(pattern: &str, u: &str) -> bool {
    let Some((u_scheme, u_rest)) = u.trim().split_once("://") else { return false };
    let u_scheme = u_scheme.to_ascii_lowercase();
    if u_scheme != "http" && u_scheme != "https" {
        return false;
    }
    let Some(u_host) = web_host(u) else { return false };
    if pattern == "<all_urls>" {
        return true;
    }
    let Some((p_scheme, p_rest)) = pattern.split_once("://") else { return false };
    let p_scheme = p_scheme.to_ascii_lowercase();
    if p_scheme != "*" && p_scheme != u_scheme {
        return false;
    }
    let p_host = p_rest.split('/').next().unwrap_or("").to_ascii_lowercase();
    let p_host = p_host.split(':').next().unwrap_or(&p_host);
    if p_host == "*" {
        return true;
    }
    if let Some(suffix) = p_host.strip_prefix("*.") {
        return u_host == suffix || u_host.ends_with(&format!(".{suffix}"));
    }
    let _ = u_rest;
    u_host == p_host
}

fn host_label_from_pattern(pattern: &str) -> String {
    if let Some((_, rest)) = pattern.split_once("://") {
        let host = rest.split('/').next().unwrap_or(rest);
        host.trim_start_matches("*.").to_string()
    } else {
        pattern.to_string()
    }
}

/// Best active web URL for evaluating "This site" (current active web tab, split partner web tab,
/// or last recorded web tab hint).
pub fn active_web_url(s: &State) -> Option<String> {
    if let Some(id) = s.b.current().active {
        if !s.is_native_tab(id)
            && let Some(t) = s.b.tab(id)
            && web_host(&t.url).is_some()
        {
            return Some(t.url.clone());
        }
        if let Some(partner) = s.b.current().split_of(id).and_then(|x| x.partner(id))
            && !s.is_native_tab(partner)
            && let Some(t) = s.b.tab(partner)
            && web_host(&t.url).is_some()
        {
            return Some(t.url.clone());
        }
    }
    s.ext_manager.active_site_hint.clone()
}

// ---- Dock pinning -------------------------------------------------------------------------------

/// True when `pinned_extensions` is actively controlled (either non-empty in config or explicitly
/// cleared by unpinning the last pinned extension).
pub fn has_explicit_pins(s: &State) -> bool {
    !s.config.sidebar.pinned_extensions.is_empty() || s.ext_manager.pins_cleared
}

/// True when extension `id` is currently pinned, that is kept in the sidebar's dock. With no pins
/// set, the dock holds every extension with a page (`extensions::dock_extensions`), so each of
/// them counts as pinned and a page-less one does not.
pub fn is_pinned(s: &State, id: &str) -> bool {
    if has_explicit_pins(s) {
        return s.config.sidebar.pinned_extensions.iter().any(|p| p == id);
    }
    s.extensions.iter().any(|e| e.id == id && e.page.is_some())
}

/// Selects the extensions to show beside the address and the overflow count (`+N`).
pub fn toolbar_extensions(s: &State) -> (Vec<&Extension>, usize) {
    if !s.config.sidebar.extensions {
        return (vec![], 0);
    }
    let with_page: Vec<&Extension> = s.extensions.iter().filter(|e| e.page.is_some()).collect();
    if has_explicit_pins(s) {
        let pinned: Vec<&Extension> = s
            .config
            .sidebar
            .pinned_extensions
            .iter()
            .filter_map(|id| with_page.iter().copied().find(|e| e.id == *id))
            .collect();
        let mut shown: Vec<&Extension> = pinned.iter().take(MAX_PINNED_TOOLBAR).copied().collect();
        let more = pinned.len().saturating_sub(shown.len());
        if let Some(open) = with_page.iter().copied().find(|e| s.popover.as_deref() == Some(e.id.as_str()))
            && !shown.iter().any(|e| e.id == open.id)
        {
            if shown.len() >= MAX_PINNED_TOOLBAR {
                shown.pop();
            }
            shown.push(open);
        }
        return (shown, more);
    }

    // Uncustomized default: preserve existing behavior (first 2 + active popover + `+N`).
    let mut shown: Vec<&Extension> = with_page.iter().take(MAX_AUTO_TOOLBAR).copied().collect();
    if let Some(open) = with_page.iter().copied().find(|e| s.popover.as_deref() == Some(e.id.as_str()))
        && !shown.iter().any(|e| e.id == open.id)
    {
        shown.pop();
        shown.push(open);
    }
    let more = with_page.len().saturating_sub(shown.len());
    (shown, more)
}

/// Toggles whether extension `id` is kept in the dock, persisting `sidebar.pinned_extensions` to
/// `config.toml` when backed by a real config directory. With no pins set the list starts from
/// the dock's default (every extension with a page), so the first unpin removes only that one.
pub fn toggle_pin(s: &mut State, id: &str) -> bool {
    let mut list: Vec<String> = if has_explicit_pins(s) {
        s.config.sidebar.pinned_extensions.clone()
    } else {
        s.extensions.iter().filter(|e| e.page.is_some()).map(|e| e.id.clone()).collect()
    };

    let now_pinned = if let Some(pos) = list.iter().position(|x| x == id) {
        list.remove(pos);
        false
    } else {
        list.push(id.to_string());
        true
    };

    s.ext_manager.pins_cleared = list.is_empty();
    s.config.sidebar.pinned_extensions = list.clone();
    if s.dir.as_os_str() != "/nonexistent" {
        let _ = save_config_key(
            &s.dir.join("config.toml"),
            Some("sidebar"),
            "pinned_extensions",
            &TomlValue::StrArray(list),
        );
    }
    now_pinned
}

// ---- State transitions --------------------------------------------------------------------------

impl State {
    /// Opens Settings → Extensions, the one extension manager: every address and button that
    /// manages extensions lands here. `focus` (a deep link's `?id=`) opens that extension's
    /// details. Asks Chromium for a fresh read. The Settings tab's id.
    pub fn open_extensions_settings(&mut self, focus: Option<&str>) -> Option<lointain_core::TabId> {
        // The page on screen now is "this site" in the details, even with Settings in front.
        if let Some(u) = active_web_url(self) {
            self.ext_manager.active_site_hint = Some(u);
        }
        self.open_settings_section(crate::settings::Section::Extensions);
        if let Some(id) = focus {
            self.ext_manager.expanded = Some(id.to_string());
            self.ext_manager.shortcuts = false;
        }
        self.refresh_extension_access();
        self.ext_refresh();
        self.dirty = true;
        self.b.current().active.filter(|&id| self.is_settings_tab(id))
    }

    /// Opens Settings → Extensions on the list (the dock's heading, the bar's Extensions).
    pub fn open_extensions_page(&mut self) {
        self.ext_manager.shortcuts = false;
        self.open_extensions_settings(None);
    }

    /// Opens Settings → Extensions on the keyboard shortcuts (`chrome://extensions/shortcuts`,
    /// `lointain://extensions/shortcuts`, the bar). The Settings tab's id.
    pub fn open_extension_shortcuts(&mut self) -> Option<lointain_core::TabId> {
        self.ext_manager.shortcuts = true;
        self.ext_manager.recording_shortcut = None;
        self.open_extensions_settings(None)
    }

    /// Opens where an extension manager's address leads (see `ext_manage::manager_page`).
    pub fn open_manager_page(&mut self, target: &lointain_core::ext_manage::ManagerTarget) -> Option<lointain_core::TabId> {
        use lointain_core::ext_manage::ManagerTarget as T;
        match target {
            T::Shortcuts => self.open_extension_shortcuts(),
            T::Extension(id) => {
                self.ext_manager.shortcuts = false;
                self.open_extensions_settings(Some(id))
            }
            T::List => {
                self.ext_manager.shortcuts = false;
                self.open_extensions_settings(None)
            }
        }
    }

    /// Refreshes real manifest + Chromium profile site-access metadata for all loaded extensions.
    pub fn refresh_extension_access(&mut self) {
        if self.dir.as_os_str() == "/nonexistent" {
            return;
        }
        let unpacked: Vec<PathBuf> = self
            .config
            .extensions
            .iter()
            .map(|p| crate::files::resolve(&self.dir, p))
            .collect();
        self.ext_manager.access = inspect_all(&self.extensions, &unpacked, &self.dir.join("Profile"));
    }
}

// ---- Unpacked folders ---------------------------------------------------------------------------

/// How many times this process started macOS's folder picker (`osascript`): a test asserts it
/// stays 0, since the picker takes focus on the person's screen.
static MAC_PICKER_OPENED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How many times this process started macOS's folder picker.
pub fn mac_picker_opened() -> usize {
    MAC_PICKER_OPENED.load(std::sync::atomic::Ordering::SeqCst)
}

/// Developer mode's "Load unpacked" (Settings, the bar): asks for a folder with macOS's own
/// picker, off the UI thread, then has Chromium load it now ([`load_folder`]). Chromium's own
/// picker is not used: it would open on its hidden page's window.
pub fn load_unpacked(s: &mut State) {
    if s.ext_bridge.picking() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    match s.ext_bridge.folder_picker.clone() {
        FolderPicker::None => {
            s.notify("No folder picker in this run: `lointain extensions load FOLDER` loads one");
            return;
        }
        FolderPicker::Answer(folder) => {
            // Read on the next poll, as the Mac's answer is.
            let _ = tx.send(Ok(folder));
            s.ext_bridge.picker = Some(rx);
            return;
        }
        FolderPicker::Mac => {}
    }
    s.ext_bridge.picker = Some(rx);
    MAC_PICKER_OPENED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    std::thread::spawn(move || {
        let out = std::process::Command::new("osascript")
            .args(["-e", "POSIX path of (choose folder with prompt \"Choose an unpacked extension folder (the one with manifest.json)\")"])
            .output();
        let picked = match out {
            Ok(o) if o.status.success() => Ok(Some(String::from_utf8_lossy(&o.stdout).trim().trim_end_matches('/').to_string())),
            Ok(_) => Ok(None),
            Err(_) => Err(()),
        };
        let _ = tx.send(picked);
        crate::hover_preview::wake_ui();
    });
}

/// The folder picker answered: `Ok(None)` when the person cancelled it.
pub fn picked_folder(s: &mut State, picked: Result<Option<String>, ()>) {
    match picked {
        Err(()) => s.notify("Could not open the folder picker"),
        Ok(None) => {}
        Ok(Some(folder)) => {
            if let Err(e) = load_folder(s, &folder, None) {
                s.notify(&e);
            }
        }
    }
}

/// Has Chromium load the unpacked extension in `folder` now (Settings, the bar, the CLI's
/// `extensions load`): checks its `manifest.json`, turns Developer mode on first when it is off
/// (Chromium loads unpacked folders only then, and Settings shows it on), and asks. Chromium
/// keeps it in its profile, so it loads at every launch after. `reply` answers the CLI.
pub fn load_folder(s: &mut State, folder: &str, reply: Option<std::sync::mpsc::Sender<lointain_core::cli::IpcResponse>>) -> Result<(), String> {
    use lointain_core::ext_manage::ExtOp;
    let abs = crate::files::resolve(&s.dir, folder);
    let abs = std::fs::canonicalize(&abs).unwrap_or(abs);
    let manifest = std::fs::read_to_string(abs.join("manifest.json")).map_err(|_| format!("No manifest.json in {}", abs.display()))?;
    serde_json::from_str::<serde_json::Value>(&manifest).map_err(|e| format!("manifest.json is not valid JSON: {e}"))?;
    if s.ext_bridge.snapshot.as_ref().is_some_and(|x| x.developer_mode_locked && !x.developer_mode) {
        return Err("Your organization keeps Developer mode off, so Chromium loads no unpacked extension".into());
    }
    if s.ext_bridge.snapshot.as_ref().is_none_or(|x| !x.developer_mode) {
        s.ext_request(ExtOp::SetDeveloperMode(true), None);
    }
    s.ext_request(ExtOp::LoadUnpacked { path: abs.to_string_lossy().into_owned() }, reply);
    Ok(())
}

/// Adds folder `folder` to `config.toml`'s `extensions` (the CLI's `extensions add` does the
/// same). The extension's name, or why the folder is not an extension.
pub fn add_unpacked(s: &mut State, folder: &str) -> Result<String, String> {
    let abs = crate::files::resolve(&s.dir, folder);
    let manifest = std::fs::read_to_string(abs.join("manifest.json")).map_err(|_| format!("No manifest.json in {}", abs.display()))?;
    let m: serde_json::Value = serde_json::from_str(&manifest).map_err(|e| format!("manifest.json is not valid JSON: {e}"))?;
    let name = m.get("name").and_then(|v| v.as_str()).unwrap_or("the extension").to_string();
    if !s.config.extensions.iter().any(|x| x == folder) {
        let mut list = s.config.extensions.clone();
        list.push(folder.to_string());
        if s.dir.as_os_str() != "/nonexistent" {
            save_config_key(&s.dir.join("config.toml"), None, "extensions", &TomlValue::StrArray(list.clone()))?;
        }
        s.config.extensions = list;
    }
    Ok(name)
}

/// `config.toml`'s folders that Chromium has not loaded yet (added since launch): the raw entry
/// and its resolved path.
pub fn pending_unpacked(s: &State) -> Vec<(String, PathBuf)> {
    s.config
        .extensions
        .iter()
        .map(|raw| (raw.clone(), crate::files::resolve(&s.dir, raw)))
        .filter(|(_, abs)| !s.unpacked_extensions.iter().any(|u| u == abs))
        .collect()
}

/// Takes folder `raw` out of `config.toml`'s `extensions`.
pub fn forget_unpacked(s: &mut State, raw: &str) {
    let mut list = s.config.extensions.clone();
    list.retain(|x| x != raw);
    if list.len() == s.config.extensions.len() {
        return;
    }
    if s.dir.as_os_str() != "/nonexistent"
        && let Err(e) = save_config_key(&s.dir.join("config.toml"), None, "extensions", &TomlValue::StrArray(list.clone()))
    {
        s.notify(&e);
        return;
    }
    s.config.extensions = list;
}

/// `config.toml`'s startup folders that load extension `id`.
pub fn startup_folders_of(s: &State, id: &str) -> Vec<String> {
    s.config
        .extensions
        .iter()
        .filter(|raw| crate::extensions::unpacked_id(&crate::files::resolve(&s.dir, raw)) == id)
        .cloned()
        .collect()
}

/// Removes extension `id`: Chromium asks the person in its own dialog, shown over Lointain
/// (see `ext_bridge`), and removes it only on their yes, whatever kind it is (from the Web
/// Store, unpacked, a startup folder, another program's). A startup folder then leaves
/// `config.toml`, so it does not come back at the next launch; its files stay on disk. One that
/// policy holds is refused here with Chromium's reason, as Chromium would. `reply` answers the
/// CLI. False when it was not asked.
pub fn remove(s: &mut State, id: &str, reply: Option<std::sync::mpsc::Sender<lointain_core::cli::IpcResponse>>) -> bool {
    use lointain_core::cli::IpcResponse;
    let info = s.ext_bridge.snapshot.as_ref().and_then(|x| x.item(id)).cloned();
    if info.as_ref().is_some_and(|i| !i.can_remove()) {
        let why = "Your organization keeps this extension installed";
        match reply {
            Some(tx) => {
                let _ = tx.send(IpcResponse::err(why));
            }
            None => s.notify(why),
        }
        return false;
    }
    if s.ext_manager.removing.is_some() || s.ext_bridge.busy().is_some_and(|op| op.waits_for_person()) {
        let why = "Chromium is already asking about removing an extension";
        match reply {
            Some(tx) => {
                let _ = tx.send(IpcResponse::err(why));
            }
            None => s.notify(why),
        }
        return false;
    }
    s.ext_manager.removing = Some(id.to_string());
    s.ext_request(lointain_core::ext_manage::ExtOp::Uninstall { id: id.to_string() }, reply);
    s.dirty = true;
    true
}

/// Stops Chromium's removal question (Settings' "Keep it"): closing the hidden manager page
/// closes its dialog, which counts as no; the page opens again with the next change.
pub fn stop_removal(s: &mut State) {
    if s.ext_manager.removing.take().is_some() && s.ext_bridge.busy().is_some_and(|op| op.waits_for_person()) {
        s.engine.send(Command::CloseTab(lointain_engine::MANAGER));
    }
    s.dirty = true;
}

/// The CLI's `lointain extensions <live cmd>`: the same controls as Settings → Extensions, made
/// by Chromium. `ext` is an id, or a name Chromium's last read (or the dock) knows. `reply` gets
/// Chromium's answer, with its read of every extension.
pub fn cli_request(s: &mut State, ext: Option<&str>, action: lointain_core::cli::ExtAction, reply: std::sync::mpsc::Sender<lointain_core::cli::IpcResponse>) {
    use lointain_core::cli::{ExtAction as A, IpcResponse};
    use lointain_core::ext_manage::{ExtOp, site_pattern};
    let id = match ext {
        None => None,
        Some(e) => match resolve_extension(s, e) {
            Some(id) => Some(id),
            None => {
                let _ = reply.send(IpcResponse::err(format!("no extension '{e}' (`lointain extensions info` lists them)")));
                return;
            }
        },
    };
    let need = |id: &Option<String>| id.clone().unwrap_or_default();
    let op = match action {
        A::Info => ExtOp::Refresh,
        A::Settings => {
            s.open_extensions_settings(id.as_deref());
            let _ = reply.send(IpcResponse::ok(serde_json::json!({ "done": "Opened Settings → Extensions" })));
            return;
        }
        A::Uninstall => {
            remove(s, &need(&id), Some(reply));
            return;
        }
        A::Enable(on) => ExtOp::SetEnabled { id: need(&id), on },
        A::Access(access) => ExtOp::SetHostAccess { id: need(&id), access },
        A::Allow(site) | A::Revoke(site) if site_pattern(&site).is_none() => {
            let _ = reply.send(IpcResponse::err(format!("'{site}' is not a web site")));
            return;
        }
        A::Allow(site) => ExtOp::AllowSite { id: need(&id), site: site_pattern(&site).unwrap_or_default() },
        A::Revoke(site) => ExtOp::RevokeSite { id: need(&id), site: site_pattern(&site).unwrap_or_default() },
        A::Private(on) => ExtOp::SetIncognito { id: need(&id), on },
        A::FileAccess(on) => ExtOp::SetFileAccess { id: need(&id), on },
        A::Errors(on) => ExtOp::SetErrorCollection { id: need(&id), on },
        A::ClearErrors => ExtOp::ClearErrors { id: need(&id) },
        A::Reload => ExtOp::Reload { id: need(&id) },
        A::Inspect => ExtOp::Inspect { id: need(&id) },
        A::DeveloperMode(on) => ExtOp::SetDeveloperMode(on),
        A::Update => ExtOp::UpdateAll,
        A::Load(folder) => {
            if let Err(e) = load_folder(s, &folder, Some(reply.clone())) {
                let _ = reply.send(IpcResponse::err(e));
            }
            return;
        }
        A::Shortcuts => ExtOp::Refresh,
        A::Shortcut { command, keys } => {
            let keybinding = match keys.as_deref() {
                None => String::new(),
                Some(k) => match lointain_core::ext_manage::parse_keybinding(k) {
                    Some(kb) => kb,
                    None => {
                        let _ = reply.send(IpcResponse::err(format!("'{k}' is not a shortcut Chromium takes (try cmd+shift+y)")));
                        return;
                    }
                },
            };
            match resolve_command(s, &need(&id), &command) {
                Ok(command) => ExtOp::SetShortcut { id: need(&id), command, keybinding },
                Err(e) => {
                    let _ = reply.send(IpcResponse::err(e));
                    return;
                }
            }
        }
        A::ShortcutScope { command, global } => match resolve_command(s, &need(&id), &command) {
            Ok(command) => ExtOp::SetShortcutScope { id: need(&id), command, global },
            Err(e) => {
                let _ = reply.send(IpcResponse::err(e));
                return;
            }
        },
    };
    s.ext_request(op, Some(reply));
}

/// One of extension `id`'s shortcuts by its name, or its description as Settings shows it (any
/// case), in Chromium's last read. `_execute_action` is also `popup`.
pub fn resolve_command(s: &State, id: &str, typed: &str) -> Result<String, String> {
    let t = typed.trim();
    let Some(info) = s.ext_bridge.snapshot.as_ref().and_then(|x| x.item(id)) else {
        // Chromium has not answered yet: let it judge the name.
        return Ok(t.to_string());
    };
    let wanted = if t.eq_ignore_ascii_case("popup") || t.eq_ignore_ascii_case("action") { "_execute_action" } else { t };
    info.commands
        .iter()
        .find(|c| c.name == wanted || (c.action && wanted == "_execute_action") || c.title().eq_ignore_ascii_case(t))
        .map(|c| c.name.clone())
        .ok_or_else(|| {
            let names: Vec<String> = info.commands.iter().map(|c| c.name.clone()).collect();
            if names.is_empty() { format!("{} has no keyboard shortcuts", info.name) } else { format!("{} has no shortcut '{t}' (it has {})", info.name, names.join(", ")) }
        })
}

/// The bar's "Turn off / Turn on <extension>" rows (`FollowupTarget::Mod`), followed by its id.
pub const BAR_TOGGLE: &str = "extmgr:toggle:";

/// Runs a bar row of the Extensions scope's MANAGE group. False for anything else.
pub fn run_bar(s: &mut State, id: &str) -> bool {
    let Some(ext) = id.strip_prefix(BAR_TOGGLE) else { return false };
    let on = s.ext_bridge.snapshot.as_ref().and_then(|x| x.item(ext)).map(|i| !i.enabled()).unwrap_or(true);
    s.ext_request(lointain_core::ext_manage::ExtOp::SetEnabled { id: ext.to_string(), on }, None);
    true
}

/// An extension id from what a person typed: an id, or a name (any case) in Chromium's last
/// read or among the loaded extensions.
pub fn resolve_extension(s: &State, typed: &str) -> Option<String> {
    let t = typed.trim();
    if lointain_core::ext_manage::is_extension_id(t) {
        return Some(t.to_string());
    }
    let by_name = |name: &str| name.eq_ignore_ascii_case(t);
    s.ext_bridge
        .snapshot
        .as_ref()
        .and_then(|x| x.items.iter().find(|i| by_name(&i.name)).map(|i| i.id.clone()))
        .or_else(|| s.extensions.iter().find(|e| by_name(&e.name)).map(|e| e.id.clone()))
}

/// Opens an extension from Settings:
/// - In live Chromium, delegates to `extensions::toggle_popup` (which opens the real CEF popover
///   over an active web tab or falls back to a tab for options / when no web page is active).
/// - In headless / demo mode (`!s.engine_live`), toggles `s.popover` directly for popup extensions
///   so the native popup presentation can be inspected and interacted with cleanly.
pub fn open_extension(s: &mut State, id: &str) {
    let Some(e) = s.extensions.iter().find(|e| e.id == id).cloned() else { return };
    if e.popup && !s.engine_live {
        if s.popover.as_deref() == Some(id) {
            s.popover = None;
        } else {
            s.popover = Some(id.to_string());
        }
        return;
    }
    // If a split partner is a live web page while a native tab is focused, open the real Chromium
    // popup over that web page so the extension has live tab context.
    if e.popup
        && s.engine_live
        && let Some(active) = s.b.current().active.filter(|&a| s.is_native_tab(a))
        && let Some(partner) = s.b.current().split_of(active).and_then(|x| x.partner(active)).filter(|t| s.created.contains(t))
        && let Some(page) = e.page.as_ref()
    {
        if s.popover.as_deref() == Some(id) {
            s.engine.send(Command::ClosePopover);
            s.popover = None;
            return;
        }
        let ext_url = format!("chrome-extension://{}/{}", e.id, page.trim_start_matches('/'));
        if s.engine.open_popover(partner.0, &ext_url) { // sweep: allow, partner web-tab fallback when native Extensions tab is active
            s.popover = Some(id.to_string());
            return;
        }
    }
    crate::extensions::toggle_popup(s, id);
}

// ---- Monogram helper ----------------------------------------------------------------------------

fn extension_tile(s: &State, e: &Extension, l: &Look, size: f32) -> El {
    match s.extension_icons.get(&e.id) {
        Some(px) => row()
            .size(size, size)
            .center()
            .radius(7.0)
            .fill(l.wash(0.05))
            .shrink_by(0.0)
            .child(el().size((size - 8.0).max(16.0), (size - 8.0).max(16.0)).radius(4.0).pixels(px)),
        None => {
            let letter = e
                .name
                .chars()
                .find(|c| c.is_alphanumeric())
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "E".into());
            row()
                .size(size, size)
                .center()
                .radius(7.0)
                .fill(crate::extensions::monogram_fill(l, &e.id))
                .shrink_by(0.0)
                .child(text(letter).font(l.font((size * 0.44).clamp(11.0, 14.0), 700.0)).color(Color::WHITE))
        }
    }
}

// ---- Dock pin button ----------------------------------------------------------------------------

fn card_border(l: &Look) -> Color {
    if l.dark { l.line.alpha(0.24) } else { l.line }
}

fn muted_fg(l: &Look) -> Color {
    l.muted
}

/// The pin that keeps an extension in the sidebar's dock (Settings → Extensions).
pub(crate) fn pin_button(e: &Extension, l: &Look, pinned: bool, key: String) -> El {
    let id = e.id.clone();
    let name = e.name.clone();
    let pin_fg = if pinned {
        if l.dark { color("#14111E") } else { Color::WHITE }
    } else {
        l.ink
    };
    let mut b = row()
        .key(key)
        .role("button")
        .focusable(true)
        .checked(pinned)
        .label(if pinned {
            format!("Unpin {name} from dock")
        } else {
            format!("Pin {name} to dock")
        })
        .size(30.0, 30.0)
        .center()
        .radius(7.0)
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            toggle_pin(s, &id);
            tx.animated();
        })
        .child(icon(&icons::PIN, 14.5).color(pin_fg));
    b = if pinned {
        b.fill(l.accent).hover_fill(l.accent.alpha(0.86))
    } else {
        b.fill(l.wash(0.06)).hover_fill(l.wash(0.11))
    };
    b
}

// ---- Headless / Native Popup Presentation Panel -------------------------------------------------

/// Renders the Air-styled extension popup panel when `!s.engine_live` (headless Rune scenes and
/// tests) and `s.popover` is open. In live Chromium (`s.engine_live == true`), CEF renders the
/// real extension popup window via `Engine::open_popover`, so this returns `None`.
pub fn popup_panel(s: &State, l: &Look, card_w: f32) -> Option<El> {
    if s.engine_live {
        return None;
    }
    let pop_id = s.popover.as_deref()?;
    let ext = s.extensions.iter().find(|e| e.id == pop_id)?;
    let active_url = active_web_url(s);
    let host = active_url
        .as_deref()
        .and_then(web_host)
        .unwrap_or_else(|| "Current tab".into());
    let ext_access = s.ext_manager.access.get(&ext.id).cloned().unwrap_or_default();
    let site_access = resolve_site_access(&ext_access, active_url.as_deref());
    let manageable = can_manage_site_access(&ext_access);

    let left_corner = s.config.sidebar.popup.eq_ignore_ascii_case("left");
    let done_fg = if l.dark { color("#14111E") } else { Color::WHITE };
    let pop_w = 316.0_f32.min((card_w - 24.0).max(220.0));
    let pop_x = if left_corner { 12.0 } else { (card_w - pop_w - 12.0).max(12.0) };

    let header = row()
        .w_full()
        .min_w(0.0)
        .gap(9.0)
        .center_y()
        .child(extension_tile(s, ext, l, 24.0))
        .child(text(ext.name.clone()).font(l.font(13.5, 620.0)).color(l.ink).truncate().grow(1.0))
        .child(
            row()
                .key("ext-popup-close")
                .role("button")
                .focusable(true)
                .label(format!("Close {} popup", ext.name))
                .size(26.0, 26.0)
                .center()
                .radius(6.0)
                .hover_fill(l.wash(0.09))
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.popover = None;
                    tx.animated();
                })
                .child(icon(&icons::CLOSE, 13.5).color(muted_fg(l))),
        );

    let mut footer = row().w_full().mt(10.0).gap(8.0).center_y();
    if manageable {
        let ext_id = ext.id.clone();
        footer = footer.child(
            row()
                .key("ext-popup-access")
                .role("button")
                .focusable(true)
                .label(format!("Site access for {} in Settings", ext.name))
                .h(30.0)
                .px(10.0)
                .gap(4.0)
                .center_y()
                .radius(7.0)
                .fill(l.wash(0.06))
                .hover_fill(l.wash(0.11))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    s.popover = None;
                    s.open_extensions_settings(Some(&ext_id));
                    tx.animated();
                })
                .child(text("Site access").font(l.font(12.0, 520.0)).color(l.ink))
                .child(icon(&icons::CHEVRON_RIGHT, 11.0).color(muted_fg(l))),
        );
    }
    footer = footer.child(spacer()).child(
        row()
            .key("ext-popup-done")
            .role("button")
            .focusable(true)
            .label("Done")
            .h(30.0)
            .px(14.0)
            .center()
            .radius(7.0)
            .fill(l.accent)
            .hover_fill(l.accent.alpha(0.86))
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                s.popover = None;
                tx.animated();
            })
            .child(text("Done").font(l.font(12.0, 580.0)).color(done_fg)),
    );

    let shadow_color = if l.dark {
        Color::BLACK.alpha(0.50)
    } else {
        color("#141E30").alpha(0.16)
    };

    let card = col()
        .key("ext-popup-panel")
        .role("dialog")
        .label(format!("{} popup", ext.name))
        .absolute(pop_x, 12.0)
        .w(pop_w)
        .padding(16.0)
        .gap(10.0)
        .radius(14.0)
        .fill(l.surface)
        .border(1.0, card_border(l))
        .shadow(10.0, 28.0, shadow_color)
        .child(header)
        .child(el().w_full().h(1.0).fill(card_border(l)))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(icon(&icons::LOCK, 12.0).color(muted_fg(l)))
                .child(text(host).font(l.font(12.5, 540.0)).color(l.ink).truncate()),
        )
        .child(
            text(format!("{} · {}", site_access.label(), site_access.detail()))
                .font(l.font(12.0, 420.0))
                .color(muted_fg(l))
                .wrap(),
        )
        .child(footer);

    Some(card)
}

/// Seeds realistic demo extensions + real manifest/profile access metadata matching
/// `target/air-twelve/review.html` `start(9)` for headless scenes and tests.
pub fn seed_demo_extensions(s: &mut State, active_site: Option<&str>, open_popup_idx: Option<usize>) {
    let ublock_id = "cjpalhdlnbpafiamejdnhcphjbkeiagm";
    let readwise_id = "jjhefcfhmnkfeepcpnilbbkaadhngkbi";
    let translate_id = "aapbdbdomjkkjkaonfhkkikfgjllcleb";

    s.extensions = vec![
        Extension {
            id: ublock_id.into(),
            name: "uBlock Origin".into(),
            page: Some("popup.html".into()),
            popup: true,
            icon: None,
        },
        Extension {
            id: readwise_id.into(),
            name: "Readwise".into(),
            page: Some("popup.html".into()),
            popup: true,
            icon: None,
        },
        Extension {
            id: translate_id.into(),
            name: "Translate".into(),
            page: Some("popup.html".into()),
            popup: true,
            icon: None,
        },
    ];
    s.extension_icons.clear();

    // Only uBlock Origin pinned initially (matches `pins: [true, false, false]` in review.html).
    s.config.sidebar.pinned_extensions = vec![ublock_id.into()];
    s.ext_manager.pins_cleared = false;
    s.ext_manager.active_site_hint = active_site.map(str::to_string);

    // Real manifest + Chromium profile states:
    // - uBlock Origin: declares <all_urls>, Chromium withholding_permissions = true -> On click
    // - Readwise: declares <all_urls>, Chromium withholding_permissions = true + runtime grant on fieldnotes.co -> This site
    // - Translate: activeTab only (no host permissions) -> On click (read-only, cannot broaden)
    s.ext_manager.access.clear();
    s.ext_manager.access.insert(
        ublock_id.into(),
        ExtensionAccess {
            manifest: ManifestAccess {
                active_tab: true,
                declared_hosts: vec!["<all_urls>".into()],
                scope: HostScope::AllSites,
                version: Some("1.62.0".into()),
            },
            profile: Some(ProfileAccess {
                withholding_permissions: Some(true),
                active_hosts: vec![],
                runtime_granted_hosts: vec![],
            }),
        },
    );
    s.ext_manager.access.insert(
        readwise_id.into(),
        ExtensionAccess {
            manifest: ManifestAccess {
                active_tab: true,
                declared_hosts: vec!["<all_urls>".into()],
                scope: HostScope::AllSites,
                version: Some("0.14.2".into()),
            },
            profile: Some(ProfileAccess {
                withholding_permissions: Some(true),
                active_hosts: vec![],
                runtime_granted_hosts: vec!["https://fieldnotes.co/*".into()],
            }),
        },
    );
    s.ext_manager.access.insert(
        translate_id.into(),
        ExtensionAccess {
            manifest: ManifestAccess {
                active_tab: true,
                declared_hosts: vec![],
                scope: HostScope::None,
                version: Some("2.0.16".into()),
            },
            profile: None,
        },
    );

    s.popover = open_popup_idx.and_then(|i| s.extensions.get(i).map(|e| e.id.clone()));
    s.ext_bridge.snapshot = Some(demo_snapshot(s, false));
}

/// What Chromium answers for the demo extensions of [`seed_demo_extensions`] (the same states:
/// uBlock withheld, Readwise granted fieldnotes.co, Translate activeTab only), plus a turned-off
/// unpacked one, so headless scenes and tests draw Chromium's full read.
pub fn demo_snapshot(s: &State, developer_mode: bool) -> lointain_core::ext_manage::Snapshot {
    use lointain_core::ext_manage::{ExtCommand, ExtInfo, HostAccess, SiteGrant, Snapshot, Toggle};
    let on = Toggle { available: true, on: true };
    let off = Toggle { available: true, on: false };
    let info = |e: &Extension, version: &str, description: &str| ExtInfo {
        id: e.id.clone(),
        name: e.name.clone(),
        version: version.into(),
        description: description.into(),
        state: "ENABLED".into(),
        location: "FROM_STORE".into(),
        may_modify: true,
        incognito: off,
        file_access: off,
        error_collection: off,
        ..Default::default()
    };
    let mut items: Vec<ExtInfo> = vec![];
    for e in &s.extensions {
        let it = match e.name.as_str() {
            "uBlock Origin" => ExtInfo {
                commands: vec![
                    ExtCommand { name: "_execute_action".into(), keybinding: "⇧⌘U".into(), active: true, action: true, ..Default::default() },
                    ExtCommand { name: "launch-element-picker".into(), description: "Block an element".into(), ..Default::default() },
                ],
                host_access: Some(HostAccess::OnClick),
                has_all_hosts: true,
                permissions: vec!["Read and change all your data on all websites".into(), "Block content on any page".into()],
                views: 1,
                options_page: Some(format!("chrome-extension://{}/dashboard.html", e.id)),
                ..info(e, "1.62.0", "Finally, an efficient blocker. Easy on CPU and memory.")
            },
            "Readwise" => ExtInfo {
                commands: vec![
                    ExtCommand { name: "save-page".into(), description: "Save this page to Readwise".into(), keybinding: "⌥⇧S".into(), active: true, ..Default::default() },
                    ExtCommand { name: "open-reader".into(), description: "Open Reader".into(), keybinding: "⌃⇧R".into(), global: true, active: true, ..Default::default() },
                ],
                host_access: Some(HostAccess::OnSpecificSites),
                has_all_hosts: true,
                hosts: vec![SiteGrant { site: "https://fieldnotes.co/*".into(), granted: true }],
                permissions: vec!["Read and change your data on fieldnotes.co".into()],
                incognito: on,
                ..info(e, "0.14.2", "Save highlights from the web to Readwise.")
            },
            _ => ExtInfo {
                permissions: vec!["Read the page you click it on".into()],
                ..info(e, "2.0.16", "Translate the page you are reading.")
            },
        };
        items.push(it);
    }
    items.push(ExtInfo {
        id: "kbfnbcaeplbcioakkpcpgfkobkghlhen".into(),
        name: "Field Notes Clipper".into(),
        version: "0.3.0".into(),
        description: "An unpacked extension, turned off.".into(),
        state: "DISABLED".into(),
        location: "UNPACKED".into(),
        may_modify: true,
        host_access: Some(HostAccess::OnSpecificSites),
        hosts: vec![SiteGrant { site: "https://fieldnotes.co/*".into(), granted: false }],
        incognito: off,
        file_access: on,
        error_collection: Toggle { available: true, on: developer_mode },
        path: Some("~/code/field-notes-clipper".into()),
        errors: if developer_mode { 2 } else { 0 },
        ..Default::default()
    });
    Snapshot { developer_mode, developer_mode_locked: false, can_load_unpacked: true, incognito_available: true, items }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_never_broadens_activetab_or_specific_sites_to_all_sites() {
        let active_tab_only = inspect_manifest_json(&serde_json::json!({
            "manifest_version": 3,
            "name": "Translate",
            "permissions": ["activeTab"]
        }));
        assert_eq!(active_tab_only.scope, HostScope::None);
        assert!(active_tab_only.active_tab);
        let access = ExtensionAccess { manifest: active_tab_only, profile: None };
        assert!(!can_manage_site_access(&access));
        assert_eq!(resolve_site_access(&access, Some("https://fieldnotes.co/dolomites")), SiteAccess::OnClick);

        let no_perms = inspect_manifest_json(&serde_json::json!({
            "manifest_version": 3,
            "name": "Clock"
        }));
        let no_access = ExtensionAccess { manifest: no_perms, profile: None };
        assert!(!can_manage_site_access(&no_access));
        assert_eq!(resolve_site_access(&no_access, Some("https://fieldnotes.co/")), SiteAccess::NoSiteAccess);

        let specific = inspect_manifest_json(&serde_json::json!({
            "manifest_version": 3,
            "name": "Field Notes Helper",
            "host_permissions": ["https://fieldnotes.co/*"]
        }));
        assert_eq!(specific.scope, HostScope::SpecificSites(vec!["https://fieldnotes.co/*".into()]));
        let spec_access = ExtensionAccess { manifest: specific, profile: None };
        assert!(can_manage_site_access(&spec_access));
        assert_eq!(
            resolve_site_access(&spec_access, Some("https://fieldnotes.co/dolomites")),
            SiteAccess::ThisSite { host: "fieldnotes.co".into() }
        );
        // On another domain, still specific sites — never broadened to AllSites.
        assert!(matches!(
            resolve_site_access(&spec_access, Some("https://example.com/")),
            SiteAccess::SpecificSites { count: 1, .. }
        ));
    }

    #[test]
    fn broad_host_permissions_respect_chromium_withholding_and_runtime_grants() {
        let broad = inspect_manifest_json(&serde_json::json!({
            "manifest_version": 3,
            "name": "uBlock Origin",
            "host_permissions": ["<all_urls>"]
        }));
        assert_eq!(broad.scope, HostScope::AllSites);

        // Not withheld -> All sites.
        let unwithheld = ExtensionAccess {
            manifest: broad.clone(),
            profile: Some(ProfileAccess {
                withholding_permissions: Some(false),
                active_hosts: vec!["<all_urls>".into()],
                runtime_granted_hosts: vec![],
            }),
        };
        assert_eq!(resolve_site_access(&unwithheld, Some("https://fieldnotes.co/")), SiteAccess::AllSites);

        // Withheld with no runtime grants -> On click.
        let on_click = ExtensionAccess {
            manifest: broad.clone(),
            profile: Some(ProfileAccess {
                withholding_permissions: Some(true),
                active_hosts: vec![],
                runtime_granted_hosts: vec![],
            }),
        };
        assert_eq!(resolve_site_access(&on_click, Some("https://fieldnotes.co/")), SiteAccess::OnClick);

        // Withheld with runtime grant for fieldnotes.co -> This site on fieldnotes.co, 1 site elsewhere.
        let this_site = ExtensionAccess {
            manifest: broad,
            profile: Some(ProfileAccess {
                withholding_permissions: Some(true),
                active_hosts: vec![],
                runtime_granted_hosts: vec!["https://fieldnotes.co/*".into()],
            }),
        };
        assert_eq!(
            resolve_site_access(&this_site, Some("https://fieldnotes.co/dolomites")),
            SiteAccess::ThisSite { host: "fieldnotes.co".into() }
        );
        assert!(matches!(
            resolve_site_access(&this_site, Some("https://other.org/")),
            SiteAccess::SpecificSites { count: 1, .. }
        ));
    }

    #[test]
    fn host_pattern_matching_handles_wildcards_subdomains_and_schemes() {
        assert!(pattern_matches_url("<all_urls>", "https://fieldnotes.co/a"));
        assert!(pattern_matches_url("*://*/*", "http://example.com/"));
        assert!(pattern_matches_url("https://*.fieldnotes.co/*", "https://fieldnotes.co/"));
        assert!(pattern_matches_url("https://*.fieldnotes.co/*", "https://docs.fieldnotes.co/x"));
        assert!(!pattern_matches_url("https://*.fieldnotes.co/*", "https://notfieldnotes.co/"));
        assert!(!pattern_matches_url("https://fieldnotes.co/*", "http://fieldnotes.co/"));
        assert!(!pattern_matches_url("<all_urls>", "lointain://extensions"));
    }
}
