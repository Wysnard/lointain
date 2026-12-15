//! Managing extensions through Chromium itself, as data.
//!
//! Settings → Extensions is Lointain's only extension manager, but every change it makes is
//! Chromium's: the app keeps Chromium's own `chrome://extensions` page loaded where nobody sees
//! it and calls the API that page uses (`chrome.developerPrivate`, `chrome.management`) through
//! DevTools. Chromium checks, applies and saves each change (signed prefs, permission
//! withholding, policy), and the screen shows what Chromium reads back afterwards, never a
//! guess. This module holds what crosses that line: the operations ([`ExtOp`]), the JavaScript
//! each one runs ([`script`]), and Chromium's answer ([`Snapshot`], read by [`parse_answer`]).
//! Nothing here talks to Chromium, so all of it is tested on its own.

use serde::{Deserialize, Serialize};

/// The page whose API the app calls. Never shown.
pub const MANAGER_URL: &str = "chrome://extensions/";

/// Where Chromium lets an extension with host permissions run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HostAccess {
    /// Only when the person clicks the extension (Chromium withholds its host permissions).
    OnClick,
    /// On the sites the person allowed, one by one.
    OnSpecificSites,
    /// On every site it asked for.
    OnAllSites,
}

impl HostAccess {
    pub const ALL: [HostAccess; 3] = [HostAccess::OnClick, HostAccess::OnSpecificSites, HostAccess::OnAllSites];

    /// Chromium's name (`developerPrivate.HostAccess`).
    pub fn chromium(self) -> &'static str {
        match self {
            HostAccess::OnClick => "ON_CLICK",
            HostAccess::OnSpecificSites => "ON_SPECIFIC_SITES",
            HostAccess::OnAllSites => "ON_ALL_SITES",
        }
    }

    pub fn from_chromium(s: &str) -> Option<HostAccess> {
        HostAccess::ALL.into_iter().find(|a| a.chromium() == s)
    }

    /// The word the CLI takes and prints.
    pub fn id(self) -> &'static str {
        match self {
            HostAccess::OnClick => "on-click",
            HostAccess::OnSpecificSites => "specific",
            HostAccess::OnAllSites => "all",
        }
    }

    /// Reads the CLI's word (and a few spellings people type).
    pub fn parse(s: &str) -> Option<HostAccess> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "on-click" | "click" | "onclick" => Some(HostAccess::OnClick),
            "specific" | "specific-sites" | "on-specific-sites" | "sites" => Some(HostAccess::OnSpecificSites),
            "all" | "all-sites" | "on-all-sites" => Some(HostAccess::OnAllSites),
            _ => None,
        }
    }

    /// What Settings shows.
    pub fn label(self) -> &'static str {
        match self {
            HostAccess::OnClick => "On click",
            HostAccess::OnSpecificSites => "On specific sites",
            HostAccess::OnAllSites => "On all sites",
        }
    }
}

/// One change (or just a fresh read) asked of Chromium. Ids are Chromium extension ids.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExtOp {
    /// Reads the list and the profile's extension settings, changing nothing.
    Refresh,
    SetEnabled { id: String, on: bool },
    SetHostAccess { id: String, access: HostAccess },
    /// Grants one site (a host match pattern from [`site_pattern`]).
    AllowSite { id: String, site: String },
    /// Takes one granted site back.
    RevokeSite { id: String, site: String },
    /// Lets the extension run in private browsing.
    SetIncognito { id: String, on: bool },
    /// Lets the extension read `file://` pages.
    SetFileAccess { id: String, on: bool },
    /// Keeps the extension's errors (developer mode).
    SetErrorCollection { id: String, on: bool },
    ClearErrors { id: String },
    /// Reloads an unpacked extension from its folder (developer mode).
    Reload { id: String },
    /// Opens DevTools on the extension's background page or service worker (developer mode).
    Inspect { id: String },
    /// Chromium's Developer mode, a setting of the profile.
    SetDeveloperMode(bool),
    /// Checks for updates of every extension now.
    UpdateAll,
}

impl ExtOp {
    /// The extension this changes, if any.
    pub fn target(&self) -> Option<&str> {
        match self {
            ExtOp::Refresh | ExtOp::SetDeveloperMode(_) | ExtOp::UpdateAll => None,
            ExtOp::SetEnabled { id, .. }
            | ExtOp::SetHostAccess { id, .. }
            | ExtOp::AllowSite { id, .. }
            | ExtOp::RevokeSite { id, .. }
            | ExtOp::SetIncognito { id, .. }
            | ExtOp::SetFileAccess { id, .. }
            | ExtOp::SetErrorCollection { id, .. }
            | ExtOp::ClearErrors { id }
            | ExtOp::Reload { id }
            | ExtOp::Inspect { id } => Some(id),
        }
    }

    /// True for a change that needs Chromium's Developer mode on (Chromium's own page only
    /// shows these controls then).
    pub fn needs_developer_mode(&self) -> bool {
        matches!(self, ExtOp::SetErrorCollection { .. } | ExtOp::ClearErrors { .. } | ExtOp::Reload { .. } | ExtOp::Inspect { .. })
    }

    /// Checks the arguments before anything reaches Chromium: a well-formed id and site.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(id) = self.target()
            && !is_extension_id(id)
        {
            return Err(format!("'{id}' is not an extension id (32 letters a to p)"));
        }
        if let ExtOp::AllowSite { site, .. } | ExtOp::RevokeSite { site, .. } = self
            && site_pattern(site).as_deref() != Some(site.as_str())
        {
            return Err(format!("'{site}' is not a site pattern such as *://example.com/*"));
        }
        Ok(())
    }

    /// What the change did, for a toast or the CLI.
    pub fn done_message(&self, name: &str) -> String {
        match self {
            ExtOp::Refresh => "Extensions read from Chromium".into(),
            ExtOp::SetEnabled { on: true, .. } => format!("Turned on {name}"),
            ExtOp::SetEnabled { on: false, .. } => format!("Turned off {name}"),
            ExtOp::SetHostAccess { access, .. } => format!("{name} runs {}", access.label().to_lowercase()),
            ExtOp::AllowSite { site, .. } => format!("{name} allowed on {}", site_label(site)),
            ExtOp::RevokeSite { site, .. } => format!("{name} no longer allowed on {}", site_label(site)),
            ExtOp::SetIncognito { on: true, .. } => format!("{name} allowed in private browsing"),
            ExtOp::SetIncognito { on: false, .. } => format!("{name} kept out of private browsing"),
            ExtOp::SetFileAccess { on: true, .. } => format!("{name} can read file pages"),
            ExtOp::SetFileAccess { on: false, .. } => format!("{name} can no longer read file pages"),
            ExtOp::SetErrorCollection { on: true, .. } => format!("Collecting errors from {name}"),
            ExtOp::SetErrorCollection { on: false, .. } => format!("Stopped collecting errors from {name}"),
            ExtOp::ClearErrors { .. } => format!("Cleared {name}'s errors"),
            ExtOp::Reload { .. } => format!("Reloaded {name}"),
            ExtOp::Inspect { .. } => format!("Opened DevTools for {name}"),
            ExtOp::SetDeveloperMode(true) => "Developer mode on".into(),
            ExtOp::SetDeveloperMode(false) => "Developer mode off".into(),
            ExtOp::UpdateAll => "Checked extensions for updates".into(),
        }
    }
}

/// True when `id` has the shape of a Chromium extension id (32 letters `a` to `p`).
pub fn is_extension_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// Turns what a person types for a site (`example.com`, `https://example.com/path`,
/// `*.example.com`, `http://localhost:3000`) into the host pattern Chromium grants
/// (`*://example.com/*`). `None` when it names no host. A scheme other than http, https or `*`
/// is refused: Chromium grants runtime host access to web sites only.
pub fn site_pattern(input: &str) -> Option<String> {
    let t = input.trim();
    if t.is_empty() {
        return None;
    }
    let (scheme, rest) = match t.split_once("://") {
        Some((s, r)) => (s.to_ascii_lowercase(), r),
        None => ("*".to_string(), t),
    };
    if !matches!(scheme.as_str(), "http" | "https" | "*") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority).to_ascii_lowercase();
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => (h.to_string(), Some(p.to_string())),
        Some((_, p)) if p.is_empty() || p == "*" => return None,
        Some(_) => return None,
        None => (authority.clone(), None),
    };
    let bare = host.strip_prefix("*.").unwrap_or(&host);
    let ok = !bare.is_empty()
        && !bare.starts_with('.')
        && !bare.ends_with('.')
        && !bare.contains("..")
        && bare.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
    if !ok {
        return None;
    }
    Some(match port {
        Some(p) => format!("{scheme}://{host}:{p}/*"),
        None => format!("{scheme}://{host}/*"),
    })
}

/// A host pattern as a person reads it: `*://*.example.com/*` is `*.example.com`.
pub fn site_label(pattern: &str) -> String {
    let rest = pattern.split_once("://").map(|(_, r)| r).unwrap_or(pattern);
    let host = rest.split('/').next().unwrap_or(rest);
    if host.is_empty() || host == "*" { pattern.to_string() } else { host.to_string() }
}

/// The JavaScript the hidden manager page runs for `op`: the change, then a fresh read of the
/// profile and every extension, as one JSON string (see [`parse_answer`]). A change Chromium
/// refuses comes back as `error` beside the read, so the screen never keeps a change that did
/// not happen. Values are embedded as JSON strings, never spliced in raw.
pub fn script(op: &ExtOp) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let change = match op {
        ExtOp::Refresh => String::new(),
        ExtOp::SetEnabled { id, on } => format!("await mg.setEnabled({}, {on});", q(id)),
        ExtOp::SetHostAccess { id, access } => {
            format!("await dp.updateExtensionConfiguration({{extensionId: {}, hostAccess: {}}});", q(id), q(access.chromium()))
        }
        ExtOp::AllowSite { id, site } => format!("await dp.addHostPermission({}, {});", q(id), q(site)),
        ExtOp::RevokeSite { id, site } => format!("await dp.removeHostPermission({}, {});", q(id), q(site)),
        ExtOp::SetIncognito { id, on } => format!("await dp.updateExtensionConfiguration({{extensionId: {}, incognitoAccess: {on}}});", q(id)),
        ExtOp::SetFileAccess { id, on } => format!("await dp.updateExtensionConfiguration({{extensionId: {}, fileAccess: {on}}});", q(id)),
        ExtOp::SetErrorCollection { id, on } => {
            format!("await dp.updateExtensionConfiguration({{extensionId: {}, errorCollection: {on}}});", q(id))
        }
        ExtOp::ClearErrors { id } => format!("await dp.deleteExtensionErrors({{extensionId: {}}});", q(id)),
        // Chromium answers before the reload ends (the extension is off, "reloading"): wait for
        // it, at most 5 s, so the read shows the reloaded extension.
        ExtOp::Reload { id } => format!(
            "await dp.reload({id}, {{failQuietly: true}}); \
             for (let n = 0; n < 50; n++) {{ const it = await dp.getExtensionInfo({id}).catch(() => null); \
             if (!it || !(it.disableReasons && it.disableReasons.reloading)) break; \
             await new Promise((r) => setTimeout(r, 100)); }}",
            id = q(id)
        ),
        ExtOp::Inspect { id } => format!(
            "const it = await dp.getExtensionInfo({id}); const v = (it.views || [])[0]; \
             if (!v) throw new Error('This extension has no page or worker to inspect'); \
             await dp.openDevTools({{extensionId: {id}, renderProcessId: v.renderProcessId, renderViewId: v.renderViewId, \
             incognito: !!v.incognito, isServiceWorker: v.type === 'EXTENSION_SERVICE_WORKER_BACKGROUND'}});",
            id = q(id)
        ),
        ExtOp::SetDeveloperMode(on) => format!("await dp.updateProfileConfiguration({{inDeveloperMode: {on}}});"),
        ExtOp::UpdateAll => "await dp.autoUpdate();".into(),
    };
    format!(
        "(async () => {{ const dp = chrome.developerPrivate, mg = chrome.management; let error = null; \
         try {{ {change} }} catch (e) {{ error = String((e && e.message) || e); }} \
         {READ} }})()"
    )
}

/// Reads the profile and the list and returns them as the JSON [`Snapshot`] reads.
const READ: &str = "const [p, items] = await Promise.all([dp.getProfileConfiguration(), \
    dp.getExtensionsInfo({includeDisabled: true, includeTerminated: true})]); \
    const t = (x) => ({available: !!(x && x.isEnabled), on: !!(x && x.isActive)}); \
    return JSON.stringify({error, developer_mode: !!p.inDeveloperMode, \
    developer_mode_locked: !!p.isDeveloperModeControlledByPolicy, can_load_unpacked: !!p.canLoadUnpacked, \
    incognito_available: !!p.isIncognitoAvailable, items: items.map((i) => { \
    const rh = i.permissions && i.permissions.runtimeHostPermissions; \
    return {id: i.id, name: i.name, version: i.version || '', description: i.description || '', \
    state: i.state, location: i.location, may_modify: i.userMayModify !== false, \
    must_remain: !!i.mustRemainInstalled, host_access: rh ? rh.hostAccess : null, \
    has_all_hosts: !!(rh && rh.hasAllHosts), \
    hosts: rh ? rh.hosts.map((h) => ({site: h.host, granted: !!h.granted})) : [], \
    permissions: ((i.permissions && i.permissions.simplePermissions) || []).map((x) => x.message), \
    incognito: t(i.incognitoAccess), file_access: t(i.fileAccess), error_collection: t(i.errorCollection), \
    path: i.prettifiedPath || null, \
    errors: (i.manifestErrors || []).length + (i.runtimeErrors || []).length, \
    views: (i.views || []).length, options_page: i.optionsPage ? i.optionsPage.url : null, \
    disable_reasons: Object.keys(i.disableReasons || {}).filter((k) => i.disableReasons[k]), \
    controlled_by: i.controlledInfo ? i.controlledInfo.text : null}; })});";

/// The DevTools `Runtime.evaluate` parameters for `op`: awaited, returned by value, and marked
/// as the person's gesture (some of Chromium's calls want one).
pub fn eval_params(op: &ExtOp) -> String {
    serde_json::json!({
        "expression": script(op),
        "returnByValue": true,
        "awaitPromise": true,
        "userGesture": true,
    })
    .to_string()
}

/// A setting Chromium shows for one extension: whether it can be changed, and its value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Toggle {
    pub available: bool,
    pub on: bool,
}

/// One requested site and whether Chromium grants it now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteGrant {
    pub site: String,
    pub granted: bool,
}

/// One extension as Chromium reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// `ENABLED`, `DISABLED`, `TERMINATED`, `BLACKLISTED` / `BLOCKLISTED`.
    #[serde(default)]
    pub state: String,
    /// `FROM_STORE`, `UNPACKED`, `THIRD_PARTY`, `INSTALLED_BY_DEFAULT`, `UNKNOWN`.
    #[serde(default)]
    pub location: String,
    /// False when policy holds it (it cannot be turned off or removed here).
    #[serde(default)]
    pub may_modify: bool,
    #[serde(default)]
    pub must_remain: bool,
    /// `None` when it asks for no host permissions: nothing to choose.
    #[serde(default, deserialize_with = "host_access_opt")]
    pub host_access: Option<HostAccess>,
    #[serde(default)]
    pub has_all_hosts: bool,
    #[serde(default)]
    pub hosts: Vec<SiteGrant>,
    /// Chromium's sentences for its other permissions ("Read your browsing history").
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub incognito: Toggle,
    #[serde(default)]
    pub file_access: Toggle,
    #[serde(default)]
    pub error_collection: Toggle,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub errors: usize,
    #[serde(default)]
    pub views: usize,
    #[serde(default)]
    pub options_page: Option<String>,
    #[serde(default)]
    pub disable_reasons: Vec<String>,
    /// Who controls it, in Chromium's words, when policy does.
    #[serde(default)]
    pub controlled_by: Option<String>,
}

fn host_access_opt<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<HostAccess>, D::Error> {
    let v: Option<String> = Option::deserialize(d)?;
    Ok(v.as_deref().and_then(HostAccess::from_chromium))
}

impl ExtInfo {
    pub fn enabled(&self) -> bool {
        self.state == "ENABLED"
    }

    /// Chromium put it on its blocklist (malware, policy violation): it stays off.
    pub fn blocklisted(&self) -> bool {
        matches!(self.state.as_str(), "BLACKLISTED" | "BLOCKLISTED")
    }

    pub fn unpacked(&self) -> bool {
        self.location == "UNPACKED"
    }

    /// True when the person may turn it on or off here (policy and the blocklist may not let them).
    pub fn can_toggle(&self) -> bool {
        self.may_modify && !self.blocklisted()
    }

    /// True when the person may remove it here.
    pub fn can_remove(&self) -> bool {
        self.may_modify && !self.must_remain
    }

    /// The sites granted now, in the order Chromium lists them.
    pub fn granted_sites(&self) -> Vec<&str> {
        self.hosts.iter().filter(|h| h.granted).map(|h| h.site.as_str()).collect()
    }

    /// A short line for the list: where it runs, or why it is off.
    pub fn summary(&self) -> String {
        if self.blocklisted() {
            return "Turned off by Chromium: on its blocklist".into();
        }
        if !self.enabled() {
            return if self.disable_reasons.iter().any(|r| r.contains("permissions")) {
                "Off: it asks for new permissions".into()
            } else if self.state == "TERMINATED" {
                "Stopped: it crashed".into()
            } else {
                "Off".into()
            };
        }
        match self.host_access {
            None => "No site access".into(),
            Some(HostAccess::OnClick) => "Runs when you click it".into(),
            Some(HostAccess::OnAllSites) if self.has_all_hosts => "Runs on all sites".into(),
            Some(HostAccess::OnAllSites) => match self.hosts.len() {
                1 => format!("Runs on {}", site_label(&self.hosts[0].site)),
                n => format!("Runs on {n} sites it asked for"),
            },
            Some(HostAccess::OnSpecificSites) => {
                let granted = self.granted_sites();
                match granted.len() {
                    0 => "Runs on no site yet".into(),
                    1 => format!("Runs on {}", site_label(granted[0])),
                    n => format!("Runs on {n} sites"),
                }
            }
        }
    }
}

/// Chromium's whole answer: the profile's extension settings and every extension.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub developer_mode: bool,
    #[serde(default)]
    pub developer_mode_locked: bool,
    #[serde(default)]
    pub can_load_unpacked: bool,
    #[serde(default)]
    pub incognito_available: bool,
    #[serde(default)]
    pub items: Vec<ExtInfo>,
}

impl Snapshot {
    pub fn item(&self, id: &str) -> Option<&ExtInfo> {
        self.items.iter().find(|i| i.id == id)
    }
}

/// What one call came back with: Chromium's read, and its refusal of the change if it refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub snapshot: Snapshot,
    pub error: Option<String>,
}

#[derive(Deserialize)]
struct Wire {
    #[serde(default)]
    error: Option<String>,
    #[serde(flatten)]
    snapshot: Snapshot,
}

/// Reads a `CdpResult` for [`script`]: `ok` and the DevTools message's JSON. An exception, a
/// missing API (the page is not Chromium's manager) or a malformed answer is an `Err`; a
/// change Chromium refused is `Ok` with `error` set and the fresh read beside it.
pub fn parse_answer(ok: bool, result: &str) -> Result<Answer, String> {
    let v: serde_json::Value = serde_json::from_str(result).map_err(|e| format!("Chromium's answer was not JSON: {e}"))?;
    if !ok {
        let msg = v.get("error").and_then(|e| e.as_str().map(str::to_string).or_else(|| e.get("message").and_then(|m| m.as_str()).map(str::to_string)));
        return Err(msg.unwrap_or_else(|| "Chromium did not answer".into()));
    }
    if let Some(ex) = v.get("exceptionDetails") {
        let msg = ex
            .get("exception")
            .and_then(|e| e.get("description"))
            .and_then(|d| d.as_str())
            .or_else(|| ex.get("text").and_then(|t| t.as_str()))
            .unwrap_or("the call failed");
        return Err(msg.lines().next().unwrap_or(msg).to_string());
    }
    let value = v
        .get("result")
        .and_then(|r| r.get("value"))
        .and_then(|s| s.as_str())
        .ok_or("Chromium's answer held no value")?;
    let wire: Wire = serde_json::from_str(value).map_err(|e| format!("Chromium's answer was not a list of extensions: {e}"))?;
    Ok(Answer { snapshot: wire.snapshot, error: wire.error })
}

/// Where an address meant for an extension manager (`chrome://extensions`, Lointain's former
/// `lointain://extensions`) points: `Some(None)` for the list, `Some(Some(id))` for one
/// extension (`?id=`, `?errors=`), `None` for any other address.
pub fn manager_target(url: &str) -> Option<Option<String>> {
    let t = url.trim();
    let lower = t.to_ascii_lowercase();
    let rest = ["chrome://extensions", "lointain://extensions", "about:extensions"]
        .iter()
        .find_map(|p| lower.strip_prefix(p).map(|r| &t[t.len() - r.len()..]))?;
    // `chrome://extensions-frame` and the like are other pages.
    if !(rest.is_empty() || rest.starts_with(['/', '?', '#'])) {
        return None;
    }
    let query = rest.split_once('?').map(|(_, q)| q.split('#').next().unwrap_or(q)).unwrap_or("");
    let id = query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| matches!(*k, "id" | "errors"))
        .map(|(_, v)| v.trim().to_ascii_lowercase())
        .filter(|v| is_extension_id(v));
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "cfgkpmnofieeifbffhinkhnpglkipllp";

    #[test]
    fn manager_addresses_point_at_settings_with_the_extension_kept() {
        assert_eq!(manager_target("chrome://extensions"), Some(None));
        assert_eq!(manager_target("chrome://extensions/"), Some(None));
        assert_eq!(manager_target("CHROME://EXTENSIONS/"), Some(None));
        assert_eq!(manager_target("lointain://extensions"), Some(None));
        assert_eq!(manager_target(&format!("chrome://extensions/?id={ID}")), Some(Some(ID.into())));
        assert_eq!(manager_target(&format!("chrome://extensions/?errors={ID}")), Some(Some(ID.into())));
        assert_eq!(manager_target(&format!("lointain://extensions?id={ID}#x")), Some(Some(ID.into())));
        assert_eq!(manager_target("chrome://extensions/shortcuts"), Some(None));
        // A malformed id opens the list, never an empty selection.
        assert_eq!(manager_target("chrome://extensions/?id=not-an-id"), Some(None));
        assert_eq!(manager_target("chrome://extensions-frame/"), None);
        assert_eq!(manager_target("https://example.com/chrome://extensions"), None);
        assert_eq!(manager_target("lointain://settings"), None);
    }

    #[test]
    fn sites_people_type_become_patterns_chromium_grants() {
        assert_eq!(site_pattern("example.com").as_deref(), Some("*://example.com/*"));
        assert_eq!(site_pattern(" https://Example.com/a?b ").as_deref(), Some("https://example.com/*"));
        assert_eq!(site_pattern("*.wikipedia.org").as_deref(), Some("*://*.wikipedia.org/*"));
        assert_eq!(site_pattern("http://localhost:3000").as_deref(), Some("http://localhost:3000/*"));
        assert_eq!(site_pattern("*://example.com/*").as_deref(), Some("*://example.com/*"));
        for bad in ["", "file:///etc", "chrome://settings", "exa mple.com", "..com", "example.com:", "a.com:x"] {
            assert_eq!(site_pattern(bad), None, "{bad}");
        }
        assert_eq!(site_label("*://*.wikipedia.org/*"), "*.wikipedia.org");
        assert_eq!(site_label("<all_urls>"), "<all_urls>");
    }

    #[test]
    fn ops_refuse_bad_ids_and_sites_before_chromium_sees_them() {
        assert!(ExtOp::SetEnabled { id: ID.into(), on: false }.validate().is_ok());
        assert!(ExtOp::SetEnabled { id: "abc".into(), on: false }.validate().is_err());
        assert!(ExtOp::Reload { id: "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz".into() }.validate().is_err());
        assert!(ExtOp::AllowSite { id: ID.into(), site: "*://example.com/*".into() }.validate().is_ok());
        assert!(ExtOp::AllowSite { id: ID.into(), site: "example.com".into() }.validate().is_err(), "sites go through site_pattern first");
        assert!(ExtOp::Refresh.validate().is_ok());
        assert!(ExtOp::Reload { id: ID.into() }.needs_developer_mode());
        assert!(!ExtOp::SetEnabled { id: ID.into(), on: true }.needs_developer_mode());
    }

    #[test]
    fn scripts_embed_values_as_json_and_always_read_back() {
        let s = script(&ExtOp::SetHostAccess { id: ID.into(), access: HostAccess::OnClick });
        assert!(s.contains(&format!("dp.updateExtensionConfiguration({{extensionId: \"{ID}\", hostAccess: \"ON_CLICK\"}})")), "{s}");
        assert!(s.contains("getExtensionsInfo"), "every change reads Chromium back");
        // A quote in a value cannot end the string it sits in.
        let evil = script(&ExtOp::AllowSite { id: ID.into(), site: "x\"); alert(1); (\"".into() });
        assert!(evil.contains(r#""x\"); alert(1); (\"""#), "{evil}");
        let p: serde_json::Value = serde_json::from_str(&eval_params(&ExtOp::Refresh)).unwrap();
        assert_eq!(p["userGesture"], true);
        assert_eq!(p["awaitPromise"], true);
        assert_eq!(p["returnByValue"], true);
        for op in [
            ExtOp::SetEnabled { id: ID.into(), on: true },
            ExtOp::SetDeveloperMode(true),
            ExtOp::Inspect { id: ID.into() },
            ExtOp::UpdateAll,
        ] {
            let s = script(&op);
            assert!(s.starts_with("(async () => {") && s.ends_with("})()"), "{s}");
        }
    }

    fn wire(value: serde_json::Value) -> String {
        serde_json::json!({ "result": { "type": "string", "value": value.to_string() } }).to_string()
    }

    #[test]
    fn answers_read_chromiums_state_and_its_refusals() {
        let result = wire(serde_json::json!({
            "error": null, "developer_mode": true, "developer_mode_locked": false, "can_load_unpacked": true,
            "incognito_available": true,
            "items": [{
                "id": ID, "name": "Probe Ext", "version": "1.0", "description": "probe", "state": "ENABLED",
                "location": "UNPACKED", "may_modify": true, "must_remain": false, "host_access": "ON_SPECIFIC_SITES",
                "has_all_hosts": false,
                "hosts": [{"site": "https://example.com/*", "granted": true}, {"site": "https://*.wikipedia.org/*", "granted": false}],
                "permissions": ["Read your browsing history"], "incognito": {"available": true, "on": false},
                "file_access": {"available": true, "on": true}, "error_collection": {"available": true, "on": false},
                "path": "~/ext", "errors": 2, "views": 1, "options_page": null, "disable_reasons": [], "controlled_by": null
            }]
        }));
        let a = parse_answer(true, &result).unwrap();
        assert_eq!(a.error, None);
        assert!(a.snapshot.developer_mode);
        let it = a.snapshot.item(ID).unwrap();
        assert_eq!(it.host_access, Some(HostAccess::OnSpecificSites));
        assert_eq!(it.granted_sites(), vec!["https://example.com/*"]);
        assert_eq!(it.summary(), "Runs on example.com");
        assert!(it.enabled() && it.unpacked() && it.can_toggle() && it.can_remove());

        let refused = wire(serde_json::json!({ "error": "chrome.management.uninstall requires a user gesture.", "items": [] }));
        let a = parse_answer(true, &refused).unwrap();
        assert_eq!(a.error.as_deref(), Some("chrome.management.uninstall requires a user gesture."));

        let thrown = serde_json::json!({ "result": {}, "exceptionDetails": { "text": "Uncaught", "exception": { "description": "TypeError: Cannot read properties of undefined (reading 'getExtensionsInfo')\n    at x" } } }).to_string();
        assert_eq!(parse_answer(true, &thrown).unwrap_err(), "TypeError: Cannot read properties of undefined (reading 'getExtensionsInfo')");
        assert_eq!(parse_answer(false, r#"{"error":"tab not found in Chromium"}"#).unwrap_err(), "tab not found in Chromium");
        assert!(parse_answer(true, "{}").is_err());
    }

    #[test]
    fn summaries_say_where_it_runs_or_why_it_is_off() {
        let mut it = ExtInfo { state: "ENABLED".into(), may_modify: true, ..Default::default() };
        assert_eq!(it.summary(), "No site access");
        it.host_access = Some(HostAccess::OnClick);
        assert_eq!(it.summary(), "Runs when you click it");
        it.host_access = Some(HostAccess::OnAllSites);
        it.has_all_hosts = true;
        assert_eq!(it.summary(), "Runs on all sites");
        it.state = "DISABLED".into();
        assert_eq!(it.summary(), "Off");
        it.disable_reasons = vec!["permissions_increase".into()];
        assert_eq!(it.summary(), "Off: it asks for new permissions");
        it.state = "BLOCKLISTED".into();
        assert!(!it.can_toggle());
        it.state = "ENABLED".into();
        it.must_remain = true;
        assert!(!it.can_remove(), "policy-installed extensions stay");
    }
}
