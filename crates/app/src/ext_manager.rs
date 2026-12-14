//! Native Extension Management (`lointain://extensions`), toolbar pinning, popup presentation,
//! and real Chromium site-access inspection.
//!
//! Security & truthfulness contract:
//! - Site access is read from each extension's real `manifest.json` (`host_permissions`, MV2
//!   host patterns in `permissions`, `content_scripts[].matches`, `activeTab`) combined with
//!   Chromium's profile `Secure Preferences` / `Preferences` (`withholding_permissions`,
//!   `active_permissions`, `runtime_granted_permissions`).
//! - Lointain never fabricates local-only permission toggles that Chromium does not enforce, and
//!   never broadens an extension's access beyond its declared manifest host permissions.
//! - Changing site access opens Chromium's real per-extension details page
//!   (`chrome://extensions/?id=<id>`), where Chromium updates `ScriptingPermissionsModifier` and
//!   writes signed prefs that Lointain's profile watcher reloads automatically.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lointain_core::config_edit::{TomlValue, save_config_key};
use lointain_core::url;
use lointain_engine::Command;
use rune::{Color, Cursor, El, ScrollSpec, col, el, icon, row, spacer, text};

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

/// Transient and inspected state for native Extension Management (`lointain://extensions`).
#[derive(Clone, Debug, Default)]
pub struct ExtManagerState {
    /// True once the user explicitly unpinned the last pinned extension in this session,
    /// preventing automatic fallback from re-showing unpinned icons.
    pub pins_cleared: bool,
    /// Real manifest + Chromium profile access metadata keyed by extension id.
    pub access: HashMap<String, ExtensionAccess>,
    /// Most recent active web tab URL, used to evaluate "This site" while `lointain://extensions`
    /// is focused.
    pub active_site_hint: Option<String>,
    /// Optional status feedback shown at the bottom of `lointain://extensions`.
    pub notice: Option<String>,
}

// ---- Chromium manifest & profile inspection -----------------------------------------------------

/// Chromium's real per-extension details and Site Access URL (`chrome://extensions/?id=<id>`).
pub fn chromium_details_url(id: &str) -> String {
    format!("chrome://extensions/?id={id}")
}

/// True when the extension declares host permissions that Chromium allows configuring in
/// `chrome://extensions/?id=<id>`. Extensions without host permissions cannot be broadened.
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

// ---- Toolbar pinning ----------------------------------------------------------------------------

/// True when `pinned_extensions` is actively controlled (either non-empty in config or explicitly
/// cleared by unpinning the last pinned extension).
pub fn has_explicit_pins(s: &State) -> bool {
    !s.config.sidebar.pinned_extensions.is_empty() || s.ext_manager.pins_cleared
}

/// True when extension `id` is currently pinned beside the address.
pub fn is_pinned(s: &State, id: &str) -> bool {
    if has_explicit_pins(s) {
        return s.config.sidebar.pinned_extensions.iter().any(|p| p == id);
    }
    // Default uncustomized mode: first 2 extensions with a page.
    s.extensions
        .iter()
        .filter(|e| e.page.is_some())
        .take(MAX_AUTO_TOOLBAR)
        .any(|e| e.id == id)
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

/// Toggles toolbar pinning for extension `id`, persisting `sidebar.pinned_extensions` to
/// `config.toml` when backed by a real config directory.
pub fn toggle_pin(s: &mut State, id: &str) -> bool {
    let mut list: Vec<String> = if has_explicit_pins(s) {
        s.config.sidebar.pinned_extensions.clone()
    } else {
        s.extensions
            .iter()
            .filter(|e| e.page.is_some())
            .take(MAX_AUTO_TOOLBAR)
            .map(|e| e.id.clone())
            .collect()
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
    /// True when `id` is Lointain's built-in native Extensions tab (`lointain://extensions`).
    pub fn is_extensions_tab(&self, id: lointain_core::TabId) -> bool {
        self.b.tab(id).is_some_and(|t| url::is_extensions(&t.url))
    }

    /// True when the active tab in the current space is `lointain://extensions`.
    pub fn extensions_active(&self) -> bool {
        self.b.current().active.is_some_and(|id| self.is_extensions_tab(id))
    }

    /// Opens or focuses the native Extensions tab (`lointain://extensions`) in the current space.
    pub fn open_extensions_page(&mut self) {
        if let Some(u) = active_web_url(self) {
            self.ext_manager.active_site_hint = Some(u);
        }
        self.close_appearance();
        let existing = self.b.current().ordered().find(|&id| self.is_extensions_tab(id));
        if let Some(existing) = existing {
            if self.b.current().active != Some(existing) {
                self.select(existing);
            } else {
                self.engine.send(Command::FocusUi);
            }
            return;
        }
        self.engine.send(Command::ClosePopover);
        self.open_new_tab(url::EXTENSIONS_URL);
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

/// Opens an extension from `lointain://extensions` or Settings:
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

const MONOGRAM_COLORS: [&str; 4] = [
    "#B25439", // terracotta
    "#506BA1", // slate blue
    "#846597", // muted plum
    "#3C635C", // alpine pine
];

fn monogram_color(id: &str) -> Color {
    let idx = id.bytes().fold(0usize, |acc, b| acc.wrapping_add(b as usize)) % MONOGRAM_COLORS.len();
    color(MONOGRAM_COLORS[idx])
}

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
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "E".into());
            row()
                .size(size, size)
                .center()
                .radius(7.0)
                .fill(monogram_color(&e.id))
                .shrink_by(0.0)
                .child(text(letter).font(l.font((size * 0.44).clamp(11.0, 14.0), 700.0)).color(Color::WHITE))
        }
    }
}

// ---- Native `lointain://extensions` View --------------------------------------------------------

fn card_border(l: &Look) -> Color {
    if l.dark { l.line.alpha(0.24) } else { l.line }
}

fn muted_fg(l: &Look) -> Color {
    if l.dark { l.muted } else { l.muted }
}

/// Renders the native `lointain://extensions` tab inside the page card or split pane.
pub fn view(s: &State, l: &Look, width_hint: f32) -> El {
    let narrow = width_hint < 620.0;
    let pad_x = if narrow { 16.0 } else { 40.0 };
    let pad_y = if narrow { 18.0 } else { 26.0 };
    let r = s.theme.radius.control;
    let active_url = active_web_url(s);
    let active_host = active_url.as_deref().and_then(web_host);

    // Top pagehead matching `target/air-twelve/review.html` start(9).
    let settings_btn = row()
        .key("ext-mgr-settings")
        .role("button")
        .focusable(true)
        .label("Extension settings")
        .h(28.0)
        .px(10.0)
        .gap(5.0)
        .center_y()
        .radius(7.0)
        .fill(l.wash(0.05))
        .hover_fill(l.wash(0.10))
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.open_settings_section(crate::settings::Section::Extensions);
            tx.animated();
        })
        .child(icon(&icons::SETTINGS, 13.0).color(muted_fg(l)))
        .child(text("Settings").font(l.font(12.0, 520.0)).color(l.ink));

    let chromium_btn = row()
        .key("ext-mgr-chromium")
        .role("button")
        .focusable(true)
        .label("Manage extensions in Chromium")
        .h(28.0)
        .px(10.0)
        .gap(5.0)
        .center_y()
        .radius(7.0)
        .fill(if l.dark { l.wash(0.06) } else { l.page })
        .hover_fill(l.wash(0.10))
        .border(1.0, card_border(l))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.open_tab("chrome://extensions");
            tx.animated();
        })
        .child(icon(&icons::ARROW_UP_RIGHT, 13.0).color(muted_fg(l)))
        .child(text(if narrow { "Chromium" } else { "Manage in Chromium" }).font(l.font(12.0, 540.0)).color(l.ink));

    let pagehead = row()
        .key("ext-mgr-head")
        .w_full()
        .h(50.0)
        .px(16.0)
        .gap(9.0)
        .center_y()
        .shrink_by(0.0)
        .child(
            row()
                .size(26.0, 26.0)
                .center()
                .radius(7.0)
                .fill(l.wash(0.07))
                .shrink_by(0.0)
                .child(icon(&icons::PUZZLE, 14.5).color(l.ink)),
        )
        .child(text("Extensions").font(l.font(14.5, 620.0)).color(l.ink))
        .child(spacer())
        .child(settings_btn)
        .child(chromium_btn);

    // Section heading + subtitle (+ active site context pill when a web tab is open).
    let mut sub_row = row()
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .center_y()
        .child(
            text("Pin an extension to open it beside the address.")
                .font(l.font(13.0, 420.0))
                .color(muted_fg(l))
                .grow(1.0)
                .wrap(),
        );
    if let Some(host) = &active_host {
        sub_row = sub_row.child(
            row()
                .key("ext-mgr-active-site")
                .h(22.0)
                .px(8.0)
                .gap(5.0)
                .center_y()
                .radius(6.0)
                .fill(l.wash(0.06))
                .shrink_by(0.0)
                .child(icon(&icons::LOCK, 11.0).color(muted_fg(l)))
                .child(text(host.clone()).font(l.font(11.5, 520.0)).color(l.ink)),
        );
    }

    let mut inner = col()
        .w_full()
        .max_w(755.0)
        .min_w(0.0)
        .gap(6.0)
        .child(text("Toolbar & access").font(l.font(21.0, 650.0)).color(l.ink))
        .child(sub_row);

    if s.extensions.is_empty() {
        let empty = col()
            .key("ext-mgr-empty")
            .w_full()
            .min_w(0.0)
            .mt(12.0)
            .padding(28.0)
            .gap(10.0)
            .center()
            .radius(r + 3.0)
            .fill(if l.dark { l.surface } else { l.wash(0.025) })
            .border(1.0, card_border(l))
            .child(
                row()
                    .size(38.0, 38.0)
                    .center()
                    .radius(10.0)
                    .fill(l.wash(0.07))
                    .child(icon(&icons::PUZZLE, 20.0).color(muted_fg(l))),
            )
            .child(text("No extensions installed").font(l.font(15.0, 600.0)).color(l.ink))
            .child(
                text("Install extensions from Chromium or list unpacked folders in config.toml.")
                    .font(l.font(12.5, 420.0))
                    .color(muted_fg(l))
                    .wrap(),
            )
            .child(
                row()
                    .role("button")
                    .focusable(true)
                    .label("Open chrome://extensions")
                    .mt(4.0)
                    .h(30.0)
                    .px(12.0)
                    .gap(6.0)
                    .center()
                    .radius(7.0)
                    .fill(l.wash(0.07))
                    .hover_fill(l.wash(0.12))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        s.open_tab("chrome://extensions");
                        tx.animated();
                    })
                    .child(icon(&icons::ARROW_UP_RIGHT, 13.0).color(l.ink))
                    .child(text("Open chrome://extensions").font(l.font(12.0, 550.0)).color(l.ink)),
            );
        inner = inner.child(empty);
    } else {
        let mut list = col()
            .key("ext-mgr-list")
            .w_full()
            .min_w(0.0)
            .mt(12.0)
            .radius(r + 3.0)
            .clip_rounded(r + 3.0)
            .fill(if l.dark { l.surface } else { l.page })
            .border(1.0, card_border(l));

        for (idx, e) in s.extensions.iter().enumerate() {
            if idx > 0 {
                list = list.child(el().w_full().h(1.0).fill(card_border(l)));
            }
            list = list.child(manager_row(s, e, l, active_url.as_deref(), narrow));
        }
        inner = inner.child(list);

        inner = inner.child(
            text("Site access is enforced by Chromium. Changes made in chrome://extensions sync here automatically.")
                .font(l.font(11.5, 430.0))
                .color(muted_fg(l))
                .mt(10.0)
                .wrap(),
        );
    }

    let scroll = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .px(pad_x)
        .py(pad_y)
        .center_y()
        .child(inner);

    col()
        .key("ext-mgr-page")
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .fill(l.page)
        .child(pagehead)
        .child(el().w_full().h(1.0).fill(card_border(l)).shrink_by(0.0))
        .child(scroll)
}

fn manager_row(s: &State, e: &Extension, l: &Look, active_url: Option<&str>, narrow: bool) -> El {
    let ext_access = s.ext_manager.access.get(&e.id).cloned().unwrap_or_default();
    let site_access = resolve_site_access(&ext_access, active_url);
    let manageable = can_manage_site_access(&ext_access);
    let pinned = is_pinned(s, &e.id);
    let access_label = site_access.label();
    let access_detail = site_access.detail();

    let info = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(e.name.clone()).font(l.font(13.5, 600.0)).color(l.ink).truncate())
        .child(text(access_detail).font(l.font(12.0, 420.0)).color(muted_fg(l)).truncate());

    // Real Chromium site access control: interactive link to `chrome://extensions/?id=<id>` only
    // when the extension declares host permissions; honest read-only pill otherwise.
    let access_control = if manageable {
        let details_url = chromium_details_url(&e.id);
        row()
            .key(format!("ext-mgr-access-{}", e.id))
            .role("button")
            .focusable(true)
            .label(format!("Site access for {}: {} (manage in Chromium)", e.name, access_label))
            .h(30.0)
            .px(10.0)
            .gap(5.0)
            .center_y()
            .radius(7.0)
            .fill(l.wash(0.06))
            .hover_fill(l.wash(0.11))
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.open_tab(&details_url);
                tx.animated();
            })
            .child(text(access_label).font(l.font(12.0, 520.0)).color(l.ink))
            .child(icon(&icons::ARROW_UP_RIGHT, 11.5).color(muted_fg(l)))
    } else {
        row()
            .key(format!("ext-mgr-access-{}", e.id))
            .role("status")
            .label(format!("Site access for {}: {} (no host permissions declared)", e.name, access_label))
            .h(30.0)
            .px(10.0)
            .center_y()
            .radius(7.0)
            .fill(l.wash(0.04))
            .shrink_by(0.0)
            .child(text(access_label).font(l.font(12.0, 480.0)).color(muted_fg(l)))
    };

    let pin_btn = pin_button(e, l, pinned, format!("ext-mgr-pin-{}", e.id));

    let mut actions = row()
        .gap(7.0)
        .center_y()
        .shrink_by(0.0)
        .child(access_control);

    if e.page.is_some() {
        actions = actions.child(pin_btn);
        let id = e.id.clone();
        let name = e.name.clone();
        let is_open = s.popover.as_deref() == Some(e.id.as_str());
        let mut open_btn = row()
            .key(format!("ext-mgr-open-{}", e.id))
            .role("button")
            .focusable(true)
            .label(format!("Open {name}"))
            .h(30.0)
            .px(11.0)
            .center()
            .radius(7.0)
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                open_extension(s, &id);
                tx.animated();
            })
            .child(text("Open").font(l.font(12.0, 540.0)).color(l.ink));
        open_btn = if is_open {
            open_btn.fill(l.accent.alpha(0.14)).border(1.0, l.accent.alpha(0.45))
        } else {
            open_btn.fill(l.wash(0.06)).hover_fill(l.wash(0.11))
        };
        actions = actions.child(open_btn);
    }

    row()
        .key(format!("ext-mgr-row-{}", e.id))
        .w_full()
        .min_w(0.0)
        .px(if narrow { 11.0 } else { 14.0 })
        .py(12.0)
        .gap(11.0)
        .center_y()
        .hover_fill(l.wash(0.025))
        .child(extension_tile(s, e, l, 32.0))
        .child(info)
        .child(actions)
}

fn pin_button(e: &Extension, l: &Look, pinned: bool, key: String) -> El {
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
            format!("Unpin {name} from toolbar")
        } else {
            format!("Pin {name} to toolbar")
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

// ---- Settings -> Extensions row helpers ---------------------------------------------------------

/// Compact site-access pill/button + toolbar pin toggle for each row in `lointain://settings`
/// (`settings-card-chrome-extensions`), preserving existing Settings Extensions layout & controls.
pub fn settings_row_controls(s: &State, e: &Extension, l: &Look) -> Vec<El> {
    let mut out = Vec::new();
    let active_url = active_web_url(s);
    let ext_access = s.ext_manager.access.get(&e.id).cloned().unwrap_or_default();
    let site_access = resolve_site_access(&ext_access, active_url.as_deref());
    let access_label = site_access.label();

    if can_manage_site_access(&ext_access) {
        let details_url = chromium_details_url(&e.id);
        out.push(
            row()
                .key(format!("settings-ext-access-{}", e.id))
                .role("button")
                .focusable(true)
                .label(format!("Site access for {}: {} (manage in Chromium)", e.name, access_label))
                .h(28.0)
                .px(9.0)
                .gap(4.0)
                .center_y()
                .radius(7.0)
                .fill(l.wash(0.04))
                .hover_fill(l.wash(0.09))
                .border(1.0, card_border(l))
                .cursor(Cursor::Pointer)
                .shrink_by(0.0)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    s.open_tab(&details_url);
                    tx.animated();
                })
                .child(text(access_label).font(l.font(11.5, 500.0)).color(l.ink))
                .child(icon(&icons::ARROW_UP_RIGHT, 11.0).color(muted_fg(l))),
        );
    } else {
        out.push(
            row()
                .key(format!("settings-ext-access-{}", e.id))
                .role("status")
                .label(format!("Site access for {}: {}", e.name, access_label))
                .h(28.0)
                .px(9.0)
                .center_y()
                .radius(7.0)
                .fill(l.wash(0.03))
                .shrink_by(0.0)
                .child(text(access_label).font(l.font(11.5, 480.0)).color(muted_fg(l))),
        );
    }

    if e.page.is_some() {
        let pinned = is_pinned(s, &e.id);
        out.push(pin_button(e, l, pinned, format!("settings-ext-pin-{}", e.id)));
    }
    out
}

/// Header button in Settings -> Extensions (`Toolbar & access`) to jump straight to
/// `lointain://extensions`.
pub fn settings_toolbar_access_button(l: &Look) -> El {
    row()
        .key("settings-open-ext-manager")
        .role("button")
        .focusable(true)
        .label("Toolbar & access")
        .h(28.0)
        .px(10.0)
        .gap(5.0)
        .center_y()
        .radius(7.0)
        .fill(l.wash(0.05))
        .hover_fill(l.wash(0.10))
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.open_extensions_page();
            tx.animated();
        })
        .child(icon(&icons::PIN, 13.0).color(muted_fg(l)))
        .child(text("Toolbar & access").font(l.font(12.0, 540.0)).color(l.ink))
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
        let details_url = chromium_details_url(&ext.id);
        footer = footer.child(
            row()
                .key("ext-popup-access")
                .role("button")
                .focusable(true)
                .label(format!("Manage site access for {} in Chromium", ext.name))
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
                    s.open_tab(&details_url);
                    tx.animated();
                })
                .child(text("Site access").font(l.font(12.0, 520.0)).color(l.ink))
                .child(icon(&icons::ARROW_UP_RIGHT, 11.0).color(muted_fg(l))),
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
