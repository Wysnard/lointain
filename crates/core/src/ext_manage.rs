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
    /// Removes an extension. Chromium always asks the person first, in its own dialog (it
    /// shows one for any removal it is asked for from its manager page, and refuses without the
    /// person's gesture), so the call waits for their answer.
    Uninstall { id: String },
    /// Loads an unpacked extension from `path` (an absolute folder) now, as Chromium's own
    /// "Load unpacked" does: Chromium asks for the folder and the app hands it the one the
    /// person already picked (developer mode).
    LoadUnpacked { path: String },
    /// Sets one of an extension's keyboard shortcuts (`keybinding` in Chromium's form, from
    /// [`parse_keybinding`]; empty clears it).
    SetShortcut { id: String, command: String, keybinding: String },
    /// Makes a shortcut work everywhere on the Mac (`true`) or only in Lointain.
    SetShortcutScope { id: String, command: String, global: bool },
}

impl ExtOp {
    /// The extension this changes, if any.
    pub fn target(&self) -> Option<&str> {
        match self {
            ExtOp::Refresh | ExtOp::SetDeveloperMode(_) | ExtOp::UpdateAll | ExtOp::LoadUnpacked { .. } => None,
            ExtOp::SetEnabled { id, .. }
            | ExtOp::SetHostAccess { id, .. }
            | ExtOp::AllowSite { id, .. }
            | ExtOp::RevokeSite { id, .. }
            | ExtOp::SetIncognito { id, .. }
            | ExtOp::SetFileAccess { id, .. }
            | ExtOp::SetErrorCollection { id, .. }
            | ExtOp::ClearErrors { id }
            | ExtOp::Reload { id }
            | ExtOp::Inspect { id }
            | ExtOp::Uninstall { id }
            | ExtOp::SetShortcut { id, .. }
            | ExtOp::SetShortcutScope { id, .. } => Some(id),
        }
    }

    /// True when Chromium's answer waits for the person (its removal dialog): the app shows the
    /// dialog over its window and gives the call [`PERSON_TIMEOUT_SECS`] instead of the usual.
    pub fn waits_for_person(&self) -> bool {
        matches!(self, ExtOp::Uninstall { .. })
    }

    /// True for a change that needs Chromium's Developer mode on (Chromium's own page only
    /// shows these controls then).
    pub fn needs_developer_mode(&self) -> bool {
        matches!(
            self,
            ExtOp::SetErrorCollection { .. } | ExtOp::ClearErrors { .. } | ExtOp::Reload { .. } | ExtOp::Inspect { .. } | ExtOp::LoadUnpacked { .. }
        )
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
        if let ExtOp::LoadUnpacked { path } = self
            && !(path.starts_with('/') && path.len() > 1 && !path.contains('\0'))
        {
            return Err(format!("'{path}' is not a folder's full path"));
        }
        if let ExtOp::SetShortcut { command, .. } | ExtOp::SetShortcutScope { command, .. } = self
            && command.trim().is_empty()
        {
            return Err("Name one of the extension's shortcuts".into());
        }
        if let ExtOp::SetShortcut { keybinding, .. } = self
            && !keybinding.is_empty()
            && parse_keybinding(keybinding).as_deref() != Some(keybinding.as_str())
        {
            return Err(format!("'{keybinding}' is not a shortcut Chromium takes, like Command+Shift+Y"));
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
            ExtOp::Uninstall { .. } => format!("Removed {name}"),
            ExtOp::LoadUnpacked { .. } => format!("Loaded {name}"),
            ExtOp::SetShortcut { keybinding, .. } if keybinding.is_empty() => format!("Cleared a shortcut of {name}"),
            ExtOp::SetShortcut { keybinding, .. } => format!("{} now runs {name}", keybinding_glyphs(keybinding)),
            ExtOp::SetShortcutScope { global: true, .. } => format!("{name}'s shortcut works everywhere on your Mac"),
            ExtOp::SetShortcutScope { global: false, .. } => format!("{name}'s shortcut works only in Lointain"),
        }
    }
}

/// How long a call that waits for the person ([`ExtOp::waits_for_person`]) may take.
pub const PERSON_TIMEOUT_SECS: u64 = 300;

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
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority).to_ascii_lowercase();
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|n| n > 0) => (h.to_string(), Some(p.to_string())),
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
        // Chromium shows its own confirmation for this (always, from its manager page) and
        // answers when the person does: "canceled by user" comes back as the error.
        ExtOp::Uninstall { id } => format!("await mg.uninstall({}, {{showConfirmDialog: true}});", q(id)),
        // Chromium asks for the folder through its file dialog, which the app answers with
        // `path` (`Host::ManagerFolder`); a folder it cannot load comes back as a LoadError.
        ExtOp::LoadUnpacked { .. } => "const le = await dp.loadUnpacked({failQuietly: true, populateError: true}); \
             if (le && le.error) throw new Error(le.error);"
            .into(),
        // `updateExtensionCommand` in newer Chromium; the two older calls before it.
        ExtOp::SetShortcut { id, command, keybinding } => format!(
            "if (dp.updateExtensionCommand) await dp.updateExtensionCommand({{extensionId: {id}, commandName: {c}, keybinding: {k}}}); \
             else await dp.updateExtensionCommandKeybinding({id}, {c}, {k});",
            id = q(id),
            c = q(command),
            k = q(keybinding)
        ),
        ExtOp::SetShortcutScope { id, command, global } => format!(
            "if (dp.updateExtensionCommand) await dp.updateExtensionCommand({{extensionId: {id}, commandName: {c}, scope: {sc}}}); \
             else await dp.updateExtensionCommandScope({id}, {c}, {sc});",
            id = q(id),
            c = q(command),
            sc = q(if *global { "GLOBAL" } else { "CHROME" })
        ),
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
    controlled_by: i.controlledInfo ? i.controlledInfo.text : null, \
    commands: (i.commands || []).map((c) => ({name: c.name, description: c.description || '', \
    keybinding: c.keybinding || '', global: c.scope === 'GLOBAL', active: !!c.isActive, \
    action: !!c.isExtensionAction}))}; })});";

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
    /// Its keyboard shortcuts (the manifest's `commands`), as Chromium has them now.
    #[serde(default)]
    pub commands: Vec<ExtCommand>,
}

/// One of an extension's keyboard shortcuts, as Chromium reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtCommand {
    /// The manifest's name for it (`_execute_action` opens the popup).
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// As Chromium reads it out: on the Mac its display form (`⇧⌘Y`), empty when none is set.
    /// [`parse_keybinding`] turns it into the form Chromium takes to set one.
    #[serde(default)]
    pub keybinding: String,
    /// Works everywhere on the Mac, not only in the browser.
    #[serde(default)]
    pub global: bool,
    #[serde(default)]
    pub active: bool,
    /// The one that opens the extension's popup.
    #[serde(default)]
    pub action: bool,
}

impl ExtCommand {
    /// What the person reads: the description, or for the popup's own "Activate the extension".
    pub fn title(&self) -> String {
        if !self.description.is_empty() {
            self.description.clone()
        } else if self.action {
            "Activate the extension".into()
        } else {
            self.name.clone()
        }
    }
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
    let mut wire: Wire = serde_json::from_str(value).map_err(|e| format!("Chromium's answer was not a list of extensions: {e}"))?;
    // Lointain's own is no extension of the person's.
    wire.snapshot.items.retain(|i| i.id != crate::history_sweep::EXTENSION_ID);
    Ok(Answer { snapshot: wire.snapshot, error: wire.error })
}

// ---- Keyboard shortcuts in Chromium's form ------------------------------------------------------

/// The keys Chromium takes for an extension shortcut besides A–Z and 0–9 (its own names).
const NAMED_KEYS: [&str; 18] = [
    "Comma", "Period", "Up", "Down", "Left", "Right", "Insert", "Delete", "Home", "End", "PageUp", "PageDown", "Space", "Tab",
    "MediaNextTrack", "MediaPlayPause", "MediaPrevTrack", "MediaStop",
];

fn is_media(key: &str) -> bool {
    key.starts_with("Media")
}

/// Reads a shortcut as a person or the CLI writes it (`cmd+shift+y`, `⌘⇧Y`, `Command+Shift+Y`,
/// `ctrl+alt+period`) into Chromium's form on the Mac: modifiers in Chromium's order (`Ctrl`
/// for ⌃, `Alt` for ⌥, `Command` for ⌘, `Shift`) then one key. `None` when Chromium would
/// refuse it: no key, two keys, a key it does not take, no ⌘/⌃/⌥ (Shift alone is not enough),
/// ⌥ together with ⌃ or ⌘, or a modifier on a media key (those stand alone).
pub fn parse_keybinding(input: &str) -> Option<String> {
    let mut t = input.trim().to_string();
    // Glyphs first: ⌘⇧Y has no separators.
    for (g, word) in [("⌘", "Command+"), ("⌃", "Ctrl+"), ("⌥", "Alt+"), ("⇧", "Shift+")] {
        t = t.replace(g, word);
    }
    let (mut ctrl, mut alt, mut cmd, mut shift) = (false, false, false, false);
    let mut key: Option<String> = None;
    for raw in t.split('+').map(str::trim) {
        if raw.is_empty() {
            continue;
        }
        let low = raw.to_ascii_lowercase();
        match low.as_str() {
            "command" | "cmd" | "meta" | "super" => cmd = true,
            "ctrl" | "control" | "macctrl" => ctrl = true,
            "alt" | "option" | "opt" => alt = true,
            "shift" => shift = true,
            _ => {
                let k = if raw.chars().count() == 1 && raw.chars().all(|c| c.is_ascii_alphanumeric()) {
                    raw.to_ascii_uppercase()
                } else {
                    let alias = match low.as_str() {
                        "," => "comma",
                        "." => "period",
                        "ins" => "insert",
                        "del" => "delete",
                        "pgup" => "pageup",
                        "pgdn" | "pgdown" => "pagedown",
                        "↑" => "up",
                        "↓" => "down",
                        "←" => "left",
                        "→" => "right",
                        "⇥" => "tab",
                        "⌦" => "delete",
                        "↖" => "home",
                        "↘" => "end",
                        "⇞" => "pageup",
                        "⇟" => "pagedown",
                        other => other,
                    };
                    NAMED_KEYS.iter().find(|n| n.eq_ignore_ascii_case(alias))?.to_string()
                };
                if key.replace(k).is_some() {
                    return None;
                }
            }
        }
    }
    let key = key?;
    let any = ctrl || alt || cmd;
    if is_media(&key) {
        if any || shift {
            return None;
        }
    } else if !any || (alt && (ctrl || cmd)) {
        // Chromium drops ⌥ with ⌃ or ⌘ without a word (its update path parses with
        // `allow_ctrl_alt` off; seen in scripts/check-ext-api.sh).
        return None;
    }
    let mut out = vec![];
    for (on, name) in [(ctrl, "Ctrl"), (alt, "Alt"), (cmd, "Command"), (shift, "Shift")] {
        if on {
            out.push(name.to_string());
        }
    }
    out.push(key);
    Some(out.join("+"))
}

/// A pressed chord (Settings records one) in Chromium's form, or `None` for a key Chromium does
/// not take for extensions (F-keys, Enter, Backspace, most punctuation) or with no ⌘/⌃/⌥.
pub fn keybinding_of(chord: &crate::keys::Chord) -> Option<String> {
    use crate::keys::Key as K;
    let key = match chord.key {
        K::Char(c) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase().to_string(),
        K::Char(',') => "Comma".into(),
        K::Char('.') => "Period".into(),
        K::Up => "Up".into(),
        K::Down => "Down".into(),
        K::Left => "Left".into(),
        K::Right => "Right".into(),
        K::Tab => "Tab".into(),
        K::Space => "Space".into(),
        K::Delete => "Delete".into(),
        K::Home => "Home".into(),
        K::End => "End".into(),
        K::PageUp => "PageUp".into(),
        K::PageDown => "PageDown".into(),
        _ => return None,
    };
    let mut parts = vec![];
    for (on, name) in [(chord.ctrl, "Ctrl"), (chord.alt, "Alt"), (chord.cmd, "Command"), (chord.shift, "Shift")] {
        if on {
            parts.push(name);
        }
    }
    parts.push(&key);
    parse_keybinding(&parts.join("+"))
}

/// A shortcut in Chromium's form as the Mac writes it: `Ctrl+Command+Shift+Y` is `⌃⇧⌘Y`
/// (the Mac's modifier order: ⌃ ⌥ ⇧ ⌘). Anything it does not know stays as written.
pub fn keybinding_glyphs(keybinding: &str) -> String {
    // Chromium's read on the Mac is already in this form.
    if keybinding.is_empty() || !keybinding.contains('+') {
        return keybinding.to_string();
    }
    let tokens: Vec<&str> = keybinding.split('+').collect();
    let has = |m: &str| tokens.iter().any(|t| t.eq_ignore_ascii_case(m));
    let mut out = String::new();
    if has("Ctrl") || has("MacCtrl") {
        out.push('⌃');
    }
    if has("Alt") || has("Option") {
        out.push('⌥');
    }
    if has("Shift") {
        out.push('⇧');
    }
    if has("Command") {
        out.push('⌘');
    }
    let key = tokens.iter().rev().find(|t| !["ctrl", "macctrl", "alt", "option", "shift", "command"].contains(&t.to_ascii_lowercase().as_str()));
    let k = match key.copied().unwrap_or("") {
        "Comma" => ",".to_string(),
        "Period" => ".".to_string(),
        "Up" => "↑".to_string(),
        "Down" => "↓".to_string(),
        "Left" => "←".to_string(),
        "Right" => "→".to_string(),
        "Space" => "Space".to_string(),
        "Tab" => "⇥".to_string(),
        "Delete" => "⌦".to_string(),
        "PageUp" => "⇞".to_string(),
        "PageDown" => "⇟".to_string(),
        "Home" => "↖".to_string(),
        "End" => "↘".to_string(),
        other => other.to_string(),
    };
    out.push_str(&k);
    out
}

/// Where an extension manager's address leads in Settings → Extensions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManagerTarget {
    /// The list.
    List,
    /// One extension's details (`?id=`, `?errors=`).
    Extension(String),
    /// Keyboard shortcuts (`chrome://extensions/shortcuts`).
    Shortcuts,
}

impl ManagerTarget {
    /// The extension it opens, if one.
    pub fn extension(&self) -> Option<&str> {
        match self {
            ManagerTarget::Extension(id) => Some(id),
            _ => None,
        }
    }
}

/// Where an extension manager's address (`chrome://extensions`, `lointain://extensions`, with
/// `/shortcuts`, `?id=`, `?errors=`) leads; `None` for any other address.
pub fn manager_page(url: &str) -> Option<ManagerTarget> {
    let t = url.trim();
    let lower = t.to_ascii_lowercase();
    let rest = ["chrome://extensions", "lointain://extensions", "about:extensions"]
        .iter()
        .find_map(|p| lower.strip_prefix(p).map(|r| &t[t.len() - r.len()..]))?;
    // `chrome://extensions-frame` and the like are other pages.
    if !(rest.is_empty() || rest.starts_with(['/', '?', '#'])) {
        return None;
    }
    let path = rest.split(['?', '#']).next().unwrap_or("").trim_matches('/').to_ascii_lowercase();
    if path == "shortcuts" || path == "configurecommands" {
        return Some(ManagerTarget::Shortcuts);
    }
    let query = rest.split_once('?').map(|(_, q)| q.split('#').next().unwrap_or(q)).unwrap_or("");
    let id = query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| matches!(*k, "id" | "errors"))
        .map(|(_, v)| v.trim().to_ascii_lowercase())
        .filter(|v| is_extension_id(v));
    Some(id.map_or(ManagerTarget::List, ManagerTarget::Extension))
}

/// Where an address meant for an extension manager (`chrome://extensions`, Lointain's former
/// `lointain://extensions`) points: `Some(None)` for the list, `Some(Some(id))` for one
/// extension (`?id=`, `?errors=`), `None` for any other address.
pub fn manager_target(url: &str) -> Option<Option<String>> {
    manager_page(url).map(|t| t.extension().map(str::to_string))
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
        assert_eq!(manager_page("chrome://extensions/shortcuts"), Some(ManagerTarget::Shortcuts));
        assert_eq!(manager_page("chrome://extensions/shortcuts/"), Some(ManagerTarget::Shortcuts));
        assert_eq!(manager_page("lointain://extensions/shortcuts"), Some(ManagerTarget::Shortcuts));
        assert_eq!(manager_page("chrome://extensions/configureCommands"), Some(ManagerTarget::Shortcuts), "Chromium's old address");
        assert_eq!(manager_page(&format!("chrome://extensions/?id={ID}")), Some(ManagerTarget::Extension(ID.into())));
        assert_eq!(manager_page("chrome://extensions/"), Some(ManagerTarget::List));
        // A malformed id opens the list, never an empty selection.
        assert_eq!(manager_target("chrome://extensions/?id=not-an-id"), Some(None));
        assert_eq!(manager_target("chrome://extensions-frame/"), None);
        assert_eq!(manager_target("https://example.com/chrome://extensions"), None);
        assert_eq!(manager_target("lointain://settings"), None);
    }

    #[test]
    fn shortcuts_people_type_become_chromiums_keybindings() {
        assert_eq!(parse_keybinding("cmd+shift+y").as_deref(), Some("Command+Shift+Y"));
        assert_eq!(parse_keybinding("⌘⇧Y").as_deref(), Some("Command+Shift+Y"));
        assert_eq!(parse_keybinding("Command+Shift+Y").as_deref(), Some("Command+Shift+Y"));
        assert_eq!(parse_keybinding("shift+ctrl+cmd+period").as_deref(), Some("Ctrl+Command+Shift+Period"), "Chromium's order");
        assert_eq!(parse_keybinding("ctrl+alt+8"), None, "Chromium drops ⌥ with ⌃");
        assert_eq!(parse_keybinding("cmd+opt+8"), None, "and ⌥ with ⌘");
        assert_eq!(parse_keybinding("MacCtrl+.").as_deref(), Some("Ctrl+Period"));
        assert_eq!(parse_keybinding("opt+5").as_deref(), Some("Alt+5"));
        assert_eq!(parse_keybinding("MediaPlayPause").as_deref(), Some("MediaPlayPause"), "media keys stand alone");
        assert_eq!(parse_keybinding("cmd+pgdn").as_deref(), Some("Command+PageDown"));
        for bad in ["", "Y", "shift+y", "cmd", "cmd+y+u", "cmd+f5", "cmd+mediastop", "ctrl+é", "cmd+enter"] {
            assert_eq!(parse_keybinding(bad), None, "{bad}");
        }
        assert_eq!(keybinding_glyphs("Ctrl+Alt+Command+Shift+Y"), "⌃⌥⇧⌘Y", "the Mac's order");
        use crate::keys::Chord;
        assert_eq!(keybinding_of(&Chord::parse("cmd+shift+y").unwrap()).as_deref(), Some("Command+Shift+Y"));
        assert_eq!(keybinding_of(&Chord::parse("ctrl+.").unwrap()).as_deref(), Some("Ctrl+Period"));
        assert_eq!(keybinding_of(&Chord::parse("cmd+f5").unwrap()), None, "Chromium takes no F-keys");
        assert_eq!(keybinding_of(&Chord::parse("cmd+enter").unwrap()), None);
        assert_eq!(keybinding_glyphs("Command+Comma"), "⌘,");
        assert_eq!(keybinding_glyphs(""), "");
        // What Chromium reads out on the Mac (seen in scripts/check-ext-api.sh) parses back.
        assert_eq!(keybinding_glyphs("⇧⌘Y"), "⇧⌘Y");
        assert_eq!(parse_keybinding("⇧⌘Y").as_deref(), Some("Command+Shift+Y"));
        assert_eq!(parse_keybinding("⌥⇧8").as_deref(), Some("Alt+Shift+8"));
        assert_eq!(parse_keybinding("⌘⇞").as_deref(), Some("Command+PageUp"));
        // What Settings and the CLI send is what Chromium prints back.
        assert!(ExtOp::SetShortcut { id: ID.into(), command: "_execute_action".into(), keybinding: "Command+Shift+Y".into() }.validate().is_ok());
        assert!(ExtOp::SetShortcut { id: ID.into(), command: "x".into(), keybinding: String::new() }.validate().is_ok(), "empty clears");
        assert!(ExtOp::SetShortcut { id: ID.into(), command: "x".into(), keybinding: "cmd+shift+y".into() }.validate().is_err(), "parsed first");
        assert!(ExtOp::SetShortcut { id: ID.into(), command: " ".into(), keybinding: String::new() }.validate().is_err());
    }

    #[test]
    fn removing_loading_and_shortcuts_are_chromiums_own_calls() {
        let s = script(&ExtOp::Uninstall { id: ID.into() });
        assert!(s.contains(&format!("mg.uninstall(\"{ID}\", {{showConfirmDialog: true}})")), "Chromium asks the person: {s}");
        assert!(ExtOp::Uninstall { id: ID.into() }.waits_for_person());
        assert!(!ExtOp::SetEnabled { id: ID.into(), on: true }.waits_for_person());

        let s = script(&ExtOp::LoadUnpacked { path: "/Users/me/ext".into() });
        assert!(s.contains("dp.loadUnpacked({failQuietly: true, populateError: true})"), "{s}");
        assert!(!s.contains("/Users/me/ext"), "the folder goes through Chromium's file dialog, not the script");
        assert!(ExtOp::LoadUnpacked { path: "/Users/me/ext".into() }.needs_developer_mode());
        assert!(ExtOp::LoadUnpacked { path: "ext".into() }.validate().is_err(), "a full path");
        assert_eq!(ExtOp::LoadUnpacked { path: "/x".into() }.target(), None);

        let s = script(&ExtOp::SetShortcut { id: ID.into(), command: "_execute_action".into(), keybinding: "Command+Shift+Y".into() });
        assert!(s.contains(&format!("dp.updateExtensionCommand({{extensionId: \"{ID}\", commandName: \"_execute_action\", keybinding: \"Command+Shift+Y\"}})")), "{s}");
        assert!(s.contains("updateExtensionCommandKeybinding"), "and the older call where that is missing");
        let s = script(&ExtOp::SetShortcutScope { id: ID.into(), command: "go".into(), global: true });
        assert!(s.contains("scope: \"GLOBAL\""), "{s}");
        assert!(s.contains("commands: (i.commands || [])"), "the read carries the shortcuts");
    }

    #[test]
    fn sites_people_type_become_patterns_chromium_grants() {
        assert_eq!(site_pattern("example.com").as_deref(), Some("*://example.com/*"));
        assert_eq!(site_pattern(" https://Example.com/a?b ").as_deref(), Some("https://example.com/*"));
        assert_eq!(site_pattern("*.wikipedia.org").as_deref(), Some("*://*.wikipedia.org/*"));
        assert_eq!(site_pattern("http://localhost:3000").as_deref(), Some("http://localhost:3000/*"));
        assert_eq!(site_pattern("*://example.com/*").as_deref(), Some("*://example.com/*"));
        assert_eq!(site_pattern(r"https://evil.com\@trusted.com/").as_deref(), Some("https://evil.com/*"));
        for bad in ["", "file:///etc", "chrome://settings", "exa mple.com", "..com", "example.com:", "a.com:x", "a.com:99999", "a.com:0"] {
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
                "path": "~/ext", "errors": 2, "views": 1, "options_page": null, "disable_reasons": [], "controlled_by": null,
                "commands": [{"name": "_execute_action", "description": "", "keybinding": "Command+Shift+Y", "global": false, "active": true, "action": true}]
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
        assert_eq!(it.commands[0].keybinding, "Command+Shift+Y");
        assert_eq!(it.commands[0].title(), "Activate the extension");

        let own = wire(serde_json::json!({ "error": null, "items": [{ "id": crate::history_sweep::EXTENSION_ID, "name": "Lointain History" }, { "id": ID, "name": "Probe Ext" }] }));
        let listed: Vec<String> = parse_answer(true, &own).unwrap().snapshot.items.into_iter().map(|i| i.id).collect();
        assert_eq!(listed, [ID], "Lointain's own is no extension of the person's");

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
