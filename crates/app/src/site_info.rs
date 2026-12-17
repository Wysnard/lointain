//! Site Information & Permissions panel (approved Variant 01 — Sidebar).
//!
//! Compact `232pt` panel anchored strictly inside the `252pt` sidebar (`10pt` left/right inset,
//! `6pt` below the `36pt` address pill) so it works identically on left and right sidebars, in
//! compact `720×480` windows, and in Private Night without overlapping native CEF page windows.
//!
//! All permissions and site data are strictly origin-bound and routed through the engine seam
//! (`Command::InspectSite`, `SetSitePermission`, `ResetSitePermissions`, `ClearSiteData`) against
//! the active tab's own CEF `RequestContext` (preserving normal vs. private profile isolation and
//! never allowing permission grants on insecure origins).

use lointain_core::TabId;
use lointain_core::url;
use lointain_engine::{Command, PermissionSetting, SitePermission, SitePermissions};
use rune::{Color, Cursor, El, Key, KeyEvent, ScrollSpec, Transition, Tx, col, el, icon, row, spacer, text};

use crate::icons;
use crate::look::{Edges, Look, color};
use crate::state::State;

/// Exact top offset inside the `252pt` sidebar: `38pt` top row + `10pt` gap + `36pt` address + `6pt` gap.
pub const PANEL_TOP: f32 = 90.0;
/// Exact top offset inside the peeking sidebar (which omits the 38pt top bar): `8pt` top pad + `36pt` address + `6pt` gap.
pub const PANEL_TOP_PEEK: f32 = 50.0;
/// Exact horizontal inset inside the `252pt` sidebar (`252 - 10 - 10 = 232pt` panel width).
pub const PANEL_INSET_X: f32 = 10.0;
/// Expected panel width matching Variant 01 (`232pt`).
pub const PANEL_WIDTH: f32 = 232.0;

/// Active view inside the Site Information panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Overview,
    SiteData,
}

/// Live state for an open Site Information & Permissions panel, bound to one tab, one origin,
/// one privacy boundary, and one monotonic request generation (`req`) to reject stale updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteInfo {
    pub tab: TabId,
    pub origin: String,
    pub url: String,
    pub host: String,
    pub private: bool,
    pub secure: bool,
    pub req: u64,
    pub step: Step,
    /// Permission whose inline `Ask / Allow / Block` selector is currently expanded.
    pub open_perm: Option<SitePermission>,
    /// Highlighted option index (`0 = Ask`, `1 = Allow`, `2 = Block`) while `open_perm` is open.
    pub opt_sel: usize,
    /// Real permissions reported by CEF (`None` while waiting or if unsupported).
    pub permissions: Option<SitePermissions>,
    /// Real cookie count reported by CEF: `None` = checking, `Some(Some(n))` = count, `Some(None)` = unavailable.
    pub cookies: Option<Option<u32>>,
    /// Real origin storage usage in bytes from CDP: `None` = checking, `Some(Some(b))` = bytes, `Some(None)` = unavailable.
    pub storage_bytes: Option<Option<u64>>,
    /// True while a `ClearSiteData` command is in flight waiting for Chromium confirmation.
    pub clearing: bool,
    /// True after Chromium confirmed clearing site data for this open panel session.
    pub cleared: bool,
    /// Real error message from CEF (permission refusal, navigation mismatch, or clearing failure).
    pub error: Option<String>,
    /// The Space whose cookie jar the page lives in (`None` for a private page): its cookies
    /// and site data are that Space's own, so the panel names it ("Site data in Work").
    pub space: Option<String>,
}

/// Extracted web site context for the active tab, when eligible for Site Information (`http://` or `https://`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveSite {
    pub tab: TabId,
    pub origin: String,
    pub url: String,
    pub host: String,
    pub private: bool,
    pub secure: bool,
    pub not_secure: bool,
}

/// `active_site`'s `(secure, not_secure)` alone, without building its strings: the sidebar's
/// address pill reads them every frame.
pub fn active_site_flags(s: &State) -> (bool, bool) {
    let Some(t) = s.b.active_tab() else { return (false, false) };
    let shown = s.pending.get(&t.id).filter(|_| t.loading).unwrap_or(&t.url);
    // What `canonical_origin(shown)` checks: an http(s) scheme and a non-empty host.
    let Some((scheme, rest)) = shown.trim().split_once("://") else { return (false, false) };
    let https = scheme.eq_ignore_ascii_case("https");
    if !https && !scheme.eq_ignore_ascii_case("http") {
        return (false, false);
    }
    let Some(authority) = rest.split(['/', '?', '#']).next().filter(|h| !h.is_empty()) else { return (false, false) };
    if authority.rsplit('@').next().is_none_or(str::is_empty) {
        return (false, false);
    }
    let secure = s.secure.get(&t.id).copied().unwrap_or(false) && shown == &t.url && https;
    let not_secure = !t.loading && !secure && s.secure.contains_key(&t.id);
    (secure, not_secure)
}

/// Computes the web site identity & real connection state for the active tab, or `None` for
/// non-web tabs (`lointain://`, `chrome://`, `file://`, `about:`, or empty start screen).
pub fn active_site(s: &State) -> Option<ActiveSite> {
    let t = s.b.active_tab()?;
    let shown = s.pending.get(&t.id).filter(|_| t.loading).unwrap_or(&t.url);
    let origin = lointain_engine::canonical_origin(shown)?;
    let secure = s.secure.get(&t.id).copied().unwrap_or(false) && shown == &t.url && origin.starts_with("https://");
    let not_secure = !t.loading && !secure && s.secure.contains_key(&t.id);
    let host = url::host(shown).unwrap_or_else(|| crate::view::address_of(s, shown));
    Some(ActiveSite {
        tab: t.id,
        origin,
        url: shown.clone(),
        host,
        private: s.b.is_private(t.id),
        secure,
        not_secure,
    })
}

/// Human-readable byte size formatting for real storage usage (`1024`-based SI-style compact labels).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes == 0 {
        "0 B".into()
    } else if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        let kb = b / KB;
        if kb >= 10.0 { format!("{} KB", kb.round() as u64) } else { format!("{kb:.1} KB") }
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.1} GB", b / GB)
    }
}

/// Compact summary shown on the right of the `"Site data"` row (strictly real CEF data).
pub fn data_row_summary(info: &SiteInfo) -> String {
    if info.cleared {
        return "None".into();
    }
    match (info.storage_bytes, info.cookies) {
        (None, None) => "Checking…".into(),
        (Some(Some(bytes)), _) if bytes > 0 => format_bytes(bytes),
        (_, Some(Some(n))) if n > 0 => format!("{n} {}", if n == 1 { "cookie" } else { "cookies" }),
        (Some(Some(0)), Some(Some(0))) => "None".into(),
        (Some(Some(0)), Some(None)) | (Some(None), Some(Some(0))) => "None".into(),
        (None, Some(Some(0))) | (Some(Some(0)), None) => "Checking…".into(),
        (Some(None), Some(None)) => "Unavailable".into(),
        (None, Some(None)) | (Some(None), None) => "Checking…".into(),
        _ => "None".into(),
    }
}

/// The name of the Space whose cookie jar `tab`'s page uses (`None` for a private page).
fn jar_space(s: &State, tab: TabId) -> Option<String> {
    s.b.tab(tab).and_then(|t| s.b.space(t.space)).filter(|sp| !sp.private).map(|sp| sp.name.clone())
}

/// The panel's name for a page's cookies and storage: "Site data in Work" (each Space keeps its own), or
/// "Cookies and site data" for a private page.
pub fn data_heading(info: &SiteInfo) -> String {
    match &info.space {
        Some(name) if !info.private => format!("Site data in {name}"),
        _ => "Cookies and site data".into(),
    }
}

/// Honest detail and warning paragraph for the Site Data subview.
pub fn data_detail_copy(info: &SiteInfo) -> String {
    if info.cleared {
        return "No site data stored.".into();
    }
    let in_space = info.space.as_ref().filter(|_| !info.private).map(|n| format!("in {n}"));
    let place = if info.private { "in this private session" } else { in_space.as_deref().unwrap_or("on your Mac") };
    match (info.storage_bytes, info.cookies) {
        (None, None) => "Checking cookies and site data…".into(),
        (Some(None), Some(None)) => "Site data details are unavailable for this page.".into(),
        (Some(Some(bytes)), Some(Some(cookies))) if bytes > 0 && cookies > 0 => {
            let c_word = if cookies == 1 { "cookie" } else { "cookies" };
            format!(
                "This site stores {} and {} {} {}. Clearing it may sign you out and reset site preferences.",
                format_bytes(bytes),
                cookies,
                c_word,
                place,
            )
        }
        (Some(Some(bytes)), _) if bytes > 0 => {
            format!(
                "This site stores {} {}. Clearing it may sign you out and reset site preferences.",
                format_bytes(bytes),
                place,
            )
        }
        (_, Some(Some(cookies))) if cookies > 0 => {
            let c_word = if cookies == 1 { "cookie" } else { "cookies" };
            format!(
                "This site stores {} {} {}. Clearing it may sign you out and reset site preferences.",
                cookies,
                c_word,
                place,
            )
        }
        (Some(Some(0)), None) | (None, Some(Some(0))) | (Some(None), None) | (None, Some(None)) => {
            "Checking cookies and site data…".into()
        }
        _ => format!(
            "No cookies or quota storage reported {}. Clearing also removes local site data and may sign you out.",
            place,
        ),
    }
}

/// True when the Clear button should be enabled in the Site Data subview.
pub fn can_clear_data(info: &SiteInfo) -> bool {
    if info.cleared || info.clearing {
        return false;
    }
    !matches!((info.storage_bytes, info.cookies), (Some(None), Some(None)))
}

impl State {
    /// Opens or toggles the Site Information & Permissions panel for the active web tab.
    pub fn toggle_site_info(&mut self, tx: &mut Tx) {
        if self.site_info.is_some() {
            self.close_site_info();
            tx.focus("site-info-button", tx.focus_visible());
            tx.animated();
            return;
        }
        let Some(site) = active_site(self) else { return };
        self.dismiss_tab_menu_quiet();
        self.close_appearance();
        self.close_zoom_popover();
        self.private_info_open = false;
        self.engine.send(Command::ClosePopover);

        self.site_info_req = self.site_info_req.wrapping_add(1).max(1);
        let req = self.site_info_req;
        self.site_info = Some(SiteInfo {
            tab: site.tab,
            origin: site.origin.clone(),
            url: site.url.clone(),
            host: site.host,
            private: site.private,
            secure: site.secure,
            req,
            step: Step::Overview,
            open_perm: None,
            opt_sel: 0,
            permissions: None,
            cookies: None,
            storage_bytes: None,
            clearing: false,
            cleared: false,
            error: None,
            space: jar_space(self, site.tab),
        });
        let cmd = Command::InspectSite {
            tab: site.tab.0,
            origin: site.origin,
            url: site.url,
            req,
        };
        self.engine.send(cmd);
        tx.animated();
    }

    /// Closes the Site Information panel if open. Returns `true` if it was open.
    pub fn close_site_info(&mut self) -> bool {
        self.site_info.take().is_some()
    }

    /// Verifies that the currently open Site Information panel still matches the active tab,
    /// its privacy boundary, and its exact web origin. Closes the panel and returns `None` if stale.
    fn verified_site_info(&mut self) -> Option<(TabId, String, String, bool)> {
        let info = self.site_info.as_ref()?;
        let Some(current) = active_site(self) else {
            self.site_info = None;
            return None;
        };
        if current.tab != info.tab || current.origin != info.origin || current.private != info.private {
            self.site_info = None;
            return None;
        }
        Some((current.tab, current.origin, current.url, current.secure))
    }

    /// Dispatches a real origin-bound permission update through the engine seam.
    /// Never grants `Allow` on an insecure page and drops stale requests.
    pub fn set_site_permission(&mut self, permission: SitePermission, setting: PermissionSetting, tx: &mut Tx) {
        let Some((tab, origin, _url, is_secure)) = self.verified_site_info() else {
            tx.animated();
            return;
        };
        if let Some(info) = &mut self.site_info {
            info.open_perm = None;
            info.secure = is_secure;
        }
        // Security invariant: never grant Allow on an insecure origin (http or invalid cert).
        if !lointain_engine::can_grant_permission(&origin, is_secure, setting) {
            if let Some(info) = &mut self.site_info {
                info.error = Some("Permissions cannot be allowed on an insecure connection".into());
            }
            tx.animated();
            return;
        }
        self.site_info_req = self.site_info_req.wrapping_add(1).max(1);
        let req = self.site_info_req;
        if let Some(info) = &mut self.site_info {
            info.req = req;
            info.error = None;
        }
        let cmd = Command::SetSitePermission {
            tab: tab.0,
            origin,
            permission,
            setting,
            req,
        };
        self.engine.send(cmd);
        tx.animated();
    }

    /// Resets Camera, Microphone, Location and Notifications for the active origin back to Ask.
    pub fn reset_site_permissions(&mut self, tx: &mut Tx) {
        let Some((tab, origin, _url, is_secure)) = self.verified_site_info() else {
            tx.animated();
            return;
        };
        if !is_secure {
            return;
        }
        self.site_info_req = self.site_info_req.wrapping_add(1).max(1);
        let req = self.site_info_req;
        if let Some(info) = &mut self.site_info {
            info.req = req;
            info.open_perm = None;
            info.error = None;
        }
        let cmd = Command::ResetSitePermissions {
            tab: tab.0,
            origin,
            req,
        };
        self.engine.send(cmd);
        tx.animated();
    }

    /// Dispatches real cookie + origin storage clearing through the engine seam.
    /// Does NOT optimistically fake success; waits for `Event::SiteDataCleared`.
    pub fn clear_site_data(&mut self, tx: &mut Tx) {
        let Some((tab, origin, url, _is_secure)) = self.verified_site_info() else {
            tx.animated();
            return;
        };
        if self.site_info.as_ref().is_some_and(|i| !can_clear_data(i)) {
            return;
        }
        self.site_info_req = self.site_info_req.wrapping_add(1).max(1);
        let req = self.site_info_req;
        if let Some(info) = &mut self.site_info {
            info.req = req;
            info.clearing = true;
            info.error = None;
        }
        let cmd = Command::ClearSiteData {
            tab: tab.0,
            origin,
            url,
            req,
        };
        self.engine.send(cmd);
        tx.animated();
    }

    /// Applies an engine `SitePermissions` answer if it matches the open panel's tab, origin, and req.
    pub fn on_site_permissions(
        &mut self,
        tab: u64,
        origin: &str,
        req: u64,
        permissions: Option<SitePermissions>,
        error: Option<String>,
    ) -> bool {
        let Some(info) = &mut self.site_info else { return false };
        if info.tab.0 != tab || info.origin != origin || info.req != req {
            return false;
        }
        info.permissions = permissions;
        info.error = error;
        true
    }

    /// Applies an engine `SiteCookies` answer if it matches the open panel's tab, origin, and req.
    pub fn on_site_cookies(&mut self, tab: u64, origin: &str, req: u64, count: Option<u32>) -> bool {
        let Some(info) = &mut self.site_info else { return false };
        if info.tab.0 != tab || info.origin != origin || info.req != req {
            return false;
        }
        info.cookies = Some(count);
        true
    }

    /// Applies an engine `SiteStorage` answer if it matches the open panel's tab, origin, and req.
    pub fn on_site_storage(&mut self, tab: u64, origin: &str, req: u64, bytes: Option<u64>) -> bool {
        let Some(info) = &mut self.site_info else { return false };
        if info.tab.0 != tab || info.origin != origin || info.req != req {
            return false;
        }
        info.storage_bytes = Some(bytes);
        true
    }

    /// Applies an engine `SiteDataCleared` answer if it matches the open panel's tab, origin, and req.
    pub fn on_site_data_cleared(
        &mut self,
        tab: u64,
        origin: &str,
        req: u64,
        ok: bool,
        cookies_deleted: Option<u32>,
        storage_cleared: bool,
        error: Option<String>,
    ) -> bool {
        let Some(info) = &mut self.site_info else { return false };
        if info.tab.0 != tab || info.origin != origin || info.req != req {
            return false;
        }
        info.clearing = false;
        if ok {
            info.cleared = true;
            info.cookies = Some(Some(0));
            info.storage_bytes = Some(Some(0));
            info.error = None;
        } else {
            if cookies_deleted.is_some() {
                info.cookies = Some(Some(0));
            }
            if storage_cleared {
                info.storage_bytes = Some(Some(0));
            }
            info.error = error.or_else(|| Some("Could not clear all site data".into()));
        }
        true
    }

    /// Keeps an open Site Information panel in sync with a tab's navigation or security update,
    /// closing it immediately if the tab navigated to a different origin or non-web URL.
    pub fn sync_site_info_on_navigation(&mut self, tab: TabId, new_url: &str) -> bool {
        let Some(info) = &self.site_info else { return false };
        if info.tab != tab {
            return false;
        }
        let next_origin = lointain_engine::canonical_origin(new_url);
        if next_origin.as_deref() != Some(info.origin.as_str()) {
            self.site_info = None;
            return true;
        }
        if let Some(info) = &mut self.site_info {
            info.url = new_url.to_string();
        }
        false
    }

    /// Updates security state on an open panel when Chromium reports a loading/SSL change for its tab.
    pub fn sync_site_info_security(&mut self, tab: TabId, secure: bool) -> bool {
        let Some(info) = &mut self.site_info else { return false };
        if info.tab != tab {
            return false;
        }
        let next_secure = secure && info.origin.starts_with("https://");
        if info.secure == next_secure {
            return false;
        }
        info.secure = next_secure;
        if !next_secure {
            info.open_perm = None;
        }
        true
    }

    /// Helper for headless scenes & tests: seeds an open Site Information panel with explicit state.
    #[allow(clippy::too_many_arguments)]
    pub fn seed_site_info(
        &mut self,
        step: Step,
        secure: bool,
        permissions: Option<SitePermissions>,
        cookies: Option<Option<u32>>,
        storage_bytes: Option<Option<u64>>,
        cleared: bool,
        open_perm: Option<SitePermission>,
    ) {
        let Some(site) = active_site(self) else { return };
        self.secure.insert(site.tab, secure);
        self.site_info_req = self.site_info_req.wrapping_add(1).max(1);
        let opt_sel = open_perm
            .and_then(|p| permissions.map(|ps| ps.get(p)))
            .and_then(|v| PermissionSetting::ALL.iter().position(|&x| x == v))
            .unwrap_or(0);
        self.site_info = Some(SiteInfo {
            tab: site.tab,
            origin: site.origin,
            url: site.url,
            host: site.host,
            private: site.private,
            secure,
            req: self.site_info_req,
            step,
            open_perm,
            opt_sel,
            permissions,
            cookies,
            storage_bytes,
            clearing: false,
            cleared,
            error: None,
            space: jar_space(self, site.tab),
        });
    }
}

/// Handles keyboard navigation & Escape dismissal while Site Information is open.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(info) = s.site_info.clone() else { return false };
    let plain = !ev.mods.cmd && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.shift;

    match ev.key {
        Key::Escape => {
            if let Some(perm) = info.open_perm {
                if let Some(st) = &mut s.site_info {
                    st.open_perm = None;
                }
                tx.focus(format!("site-perm-{}", perm.id()), true);
                tx.animated();
            } else if info.step == Step::SiteData {
                if let Some(st) = &mut s.site_info {
                    st.step = Step::Overview;
                    st.error = None;
                }
                tx.focus("site-data-row", true);
                tx.animated();
            } else {
                s.close_site_info();
                tx.focus("site-info-button", true);
                tx.animated();
            }
            true
        }
        Key::Left if plain && info.open_perm.is_none() && info.step == Step::SiteData => {
            if let Some(st) = &mut s.site_info {
                st.step = Step::Overview;
                st.error = None;
            }
            tx.focus("site-data-row", true);
            tx.animated();
            true
        }
        Key::Down if plain && info.open_perm.is_some() => {
            let next = (info.opt_sel + 1) % PermissionSetting::ALL.len();
            if let Some(st) = &mut s.site_info {
                st.opt_sel = next;
            }
            let opt = PermissionSetting::ALL[next];
            tx.focus(format!("site-perm-opt-{}", opt.label().to_ascii_lowercase()), true);
            tx.instant();
            true
        }
        Key::Up if plain && info.open_perm.is_some() => {
            let next = (info.opt_sel + PermissionSetting::ALL.len() - 1) % PermissionSetting::ALL.len();
            if let Some(st) = &mut s.site_info {
                st.opt_sel = next;
            }
            let opt = PermissionSetting::ALL[next];
            tx.focus(format!("site-perm-opt-{}", opt.label().to_ascii_lowercase()), true);
            tx.instant();
            true
        }
        Key::Enter if plain && info.open_perm.is_some() => {
            if let Some(perm) = info.open_perm {
                let setting = PermissionSetting::ALL[info.opt_sel % PermissionSetting::ALL.len()];
                s.set_site_permission(perm, setting, tx);
                tx.focus(format!("site-perm-{}", perm.id()), true);
            }
            true
        }
        Key::Text(ref t) if t == " " && plain && info.open_perm.is_some() => {
            if let Some(perm) = info.open_perm {
                let setting = PermissionSetting::ALL[info.opt_sel % PermissionSetting::ALL.len()];
                s.set_site_permission(perm, setting, tx);
                tx.focus(format!("site-perm-{}", perm.id()), true);
            }
            true
        }
        _ => false,
    }
}

fn perm_icon(p: SitePermission) -> &'static rune::Icon {
    match p {
        SitePermission::Camera => &icons::CAMERA,
        SitePermission::Microphone => &icons::MICROPHONE,
        SitePermission::Location => &icons::LOCATION,
        SitePermission::Notifications => &icons::BELL,
    }
}

/// Renders the compact `232pt` Site Information & Permissions panel strictly inside the sidebar
/// (`10pt` left/right inset, `6pt` below the address pill).
pub fn panel(s: &State, l: &Look, win_h: f32, reduced_motion: bool, peeking: bool) -> Option<El> {
    let info = s.site_info.as_ref()?;
    let panel_r = 12.0;
    let panel_top = if peeking { PANEL_TOP_PEEK } else { PANEL_TOP };
    // Reserve bottom clearance so compact 720×480 windows never overlap the sidebar space footer.
    let max_panel_h = (win_h - panel_top - 56.0).max(160.0);

    let (emblem_bg, emblem_fg) = if info.secure {
        if l.dark { (color("#1D3528"), color("#7ED7A7")) } else { (color("#EFF5F0"), color("#37684C")) }
    } else if l.dark {
        (color("#381E24"), color("#F28BA8"))
    } else {
        (color("#FFF1E9"), color("#AA492F"))
    };
    let danger_fg = if l.dark { color("#F28BA8") } else { color("#B43826") };
    let danger_bg = if l.dark { color("#F28BA8").alpha(0.12) } else { color("#F6F6F6") };
    let danger_hover = if l.dark { color("#F28BA8").alpha(0.20) } else { color("#FFF1EE") };
    let subtle_bg = if l.dark { l.wash(0.08) } else { color("#F5F5F4") };
    let hover_bg = if l.dark { l.wash(0.09) } else { l.ink.alpha(0.06) };
    let icon_muted = if l.dark { l.muted } else { color("#616267") };

    // Header: 25×25 circular emblem + domain + connection state + Close (×)
    let emblem = row()
        .key("site-info-emblem")
        .size(25.0, 25.0)
        .radius(12.5)
        .center()
        .fill(emblem_bg)
        .shrink_by(0.0)
        .child(icon(if info.secure { &icons::LOCK } else { &icons::ALERT_TRIANGLE }, 14.0).color(emblem_fg));

    let status_text = if info.secure { "Connection is secure" } else { "Connection is not secure" };
    let title_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.5)
        .child(
            text(info.host.clone())
                .key("site-info-domain")
                .font(l.font(13.0, 600.0))
                .color(l.ink)
                .truncate(),
        )
        .child(
            text(status_text)
                .key("site-info-status")
                .font(l.font(11.0, 450.0))
                .color(l.muted)
                .truncate(),
        );

    let close_btn = row()
        .key("site-info-close")
        .role("button")
        .label("Close")
        .focusable(true)
        .press_on_return()
        .size(24.0, 24.0)
        .radius(6.0)
        .center()
        .shrink_by(0.0)
        .hover_fill(hover_bg)
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.close_site_info();
            tx.focus("site-info-button", tx.focus_visible());
            tx.animated();
        })
        .child(icon(&icons::CLOSE, 13.0).color(l.muted));

    let header = row()
        .key("site-info-header")
        .w_full()
        .pt(9.0)
        .pb(11.0)
        .px(3.0)
        .gap(7.0)
        .center_y()
        .child(emblem)
        .child(title_col)
        .child(close_btn);

    let mut inner = col().w_full().py(5.0).px(9.0).child(header);

    match info.step {
        Step::Overview => {
            if !info.secure {
                inner = inner.child(
                    text("Avoid entering passwords or payment details.")
                        .key("site-info-warning")
                        .font(l.font(12.0, 450.0).lh(17.5))
                        .color(l.muted)
                        .wrap()
                        .w_full()
                        .px(4.0)
                        .pb(8.0),
                );
            }

            // Hairline + PERMISSIONS / Reset header
            inner = inner.child(el().w_full().h(1.0).fill(l.line));

            let can_reset = info.secure && info.permissions.is_some_and(|p| !p.all_ask());
            let mut reset_btn = row()
                .key("site-perm-reset")
                .role("button")
                .label("Reset permissions")
                .aria_disabled(!can_reset)
                .focusable(can_reset)
                .press_on_return()
                .h(22.0)
                .px(6.0)
                .center()
                .radius(6.0)
                .child(text("Reset").font(l.font(11.5, 500.0)).color(if can_reset { l.ink.alpha(0.78) } else { l.muted }));
            if can_reset {
                reset_btn = reset_btn
                    .hover_fill(hover_bg)
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State, tx: &mut rune::Tx| s.reset_site_permissions(tx));
            } else {
                reset_btn = reset_btn.opacity(0.45);
            }

            let perm_head = row()
                .key("site-perm-head")
                .w_full()
                .pt(7.0)
                .pb(3.0)
                .px(4.0)
                .center_y()
                .child(text("PERMISSIONS").font(l.font(10.0, 650.0).tracking(0.8)).color(l.muted))
                .child(spacer())
                .child(reset_btn);
            inner = inner.child(perm_head);

            // Permission rows
            for p in SitePermission::ALL {
                let row_key = format!("site-perm-row-{}", p.id());
                let btn_key = format!("site-perm-{}", p.id());
                let is_open = info.secure && info.open_perm == Some(p);

                let selector = if !info.secure {
                    row()
                        .key(btn_key)
                        .role("button")
                        .label(format!("{} permission: Blocked", p.label()))
                        .aria_disabled(true)
                        .h(24.0)
                        .px(6.0)
                        .center_y()
                        .radius(6.0)
                        .opacity(0.45)
                        .child(text("Blocked").font(l.font(12.0, 450.0)).color(l.muted))
                } else if let Some(perms) = info.permissions {
                    let cur = perms.get(p);
                    let mut btn = row()
                        .key(btn_key)
                        .role("button")
                        .label(format!("{} permission: {}", p.label(), cur.label()))
                        .expanded(is_open)
                        .focusable(true)
                        .h(24.0)
                        .px(6.0)
                        .gap(3.0)
                        .center_y()
                        .radius(6.0)
                        .hover_fill(hover_bg)
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                            if let Some(st) = &mut s.site_info {
                                if st.open_perm == Some(p) {
                                    st.open_perm = None;
                                } else {
                                    st.open_perm = Some(p);
                                    let idx = st
                                        .permissions
                                        .and_then(|ps| PermissionSetting::ALL.iter().position(|&v| v == ps.get(p)))
                                        .unwrap_or(0);
                                    st.opt_sel = idx;
                                    let opt = PermissionSetting::ALL[idx];
                                    if tx.focus_visible() {
                                        tx.focus_when_shown(format!("site-perm-opt-{}", opt.label().to_ascii_lowercase()), true);
                                    }
                                }
                                tx.instant();
                            }
                        })
                        .child(
                            text(cur.label())
                                .font(l.font(12.0, if is_open { 550.0 } else { 450.0 }))
                                .color(if is_open { l.ink } else { l.muted }),
                        )
                        .child(icon(&icons::CHEVRONS_UP_DOWN, 11.0).color(l.muted.alpha(0.85)));
                    if !is_open {
                        btn = btn.press_on_return();
                    }
                    if is_open {
                        btn = btn.fill(subtle_bg);
                    }
                    btn
                } else {
                    let lbl = if info.error.is_some() { "Unavailable" } else { "…" };
                    row()
                        .key(btn_key)
                        .role("button")
                        .label(format!("{} permission: {}", p.label(), lbl))
                        .aria_disabled(true)
                        .h(24.0)
                        .px(6.0)
                        .center_y()
                        .opacity(0.5)
                        .child(text(lbl).font(l.font(11.5, 450.0)).color(l.muted))
                };

                let perm_row = row()
                    .key(row_key)
                    .w_full()
                    .h(35.0)
                    .px(4.0)
                    .gap(8.0)
                    .center_y()
                    .child(icon(perm_icon(p), 15.0).color(icon_muted).shrink_by(0.0))
                    .child(text(p.label()).font(l.font(12.0, 450.0)).color(l.ink).truncate().grow(1.0).min_w(0.0))
                    .child(selector);
                inner = inner.child(perm_row);

                if is_open && let Some(perms) = info.permissions {
                    let cur = perms.get(p);
                    let mut menu = col()
                        .key("site-perm-menu")
                        .role("menu")
                        .label(format!("{} options", p.label()))
                        .w_full()
                        .padding(3.0)
                        .mb(4.0)
                        .gap(1.0)
                        .radius(8.0)
                        .fill(subtle_bg)
                        .border(1.0, l.line);
                    for (idx, opt) in PermissionSetting::ALL.into_iter().enumerate() {
                        let selected = cur == opt;
                        let highlighted = info.opt_sel == idx;
                        let mut opt_row = row()
                            .key(format!("site-perm-opt-{}", opt.label().to_ascii_lowercase()))
                            .role("menuitemradio")
                            .checked(selected)
                            .label(format!("{} {}", p.label(), opt.label()))
                            .focusable(true)
                            .press_on_return()
                            .w_full()
                            .h(26.0)
                            .px(8.0)
                            .gap(6.0)
                            .center_y()
                            .radius(6.0)
                            .hover_fill(hover_bg)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                                s.set_site_permission(p, opt, tx);
                                tx.focus(format!("site-perm-{}", p.id()), tx.focus_visible());
                            })
                            .child(
                                text(opt.label())
                                    .font(l.font(12.0, if selected { 600.0 } else { 450.0 }))
                                    .color(l.ink)
                                    .grow(1.0),
                            );
                        if selected {
                            opt_row = opt_row.child(icon(&icons::CHECK, 12.0).color(if l.dark { l.accent } else { l.ink }));
                        }
                        if highlighted {
                            opt_row = opt_row.fill(hover_bg);
                        }
                        menu = menu.child(opt_row);
                    }
                    inner = inner.child(menu);
                }
            }

            if let Some(err) = &info.error {
                inner = inner.child(
                    text(err.clone())
                        .key("site-info-error")
                        .role("alert")
                        .font(l.font(11.0, 480.0).lh(15.5))
                        .color(danger_fg)
                        .wrap()
                        .w_full()
                        .px(4.0)
                        .py(4.0),
                );
            }

            // Hairline + Site data row
            inner = inner.child(el().w_full().h(1.0).fill(l.line).mt(4.0).mb(2.0));

            let summary = data_row_summary(info);
            let data_row = row()
                .key("site-data-row")
                .role("button")
                .label(format!("{}, {summary}", data_heading(info)))
                .focusable(true)
                .press_on_return()
                .w_full()
                .h(35.0)
                .px(4.0)
                .gap(8.0)
                .center_y()
                .radius(7.0)
                .hover_fill(hover_bg)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    if let Some(st) = &mut s.site_info {
                        st.step = Step::SiteData;
                        st.open_perm = None;
                        st.error = None;
                    }
                    tx.focus_when_shown("site-data-back", tx.focus_visible());
                    tx.animated();
                })
                .child(icon(&icons::COOKIE, 15.0).color(icon_muted).shrink_by(0.0))
                .child(text(data_heading(info)).key("site-data-label").font(l.font(12.0, 450.0)).color(l.ink).truncate().grow(1.0).min_w(0.0))
                .child(
                    text(summary)
                        .key("site-data-summary")
                        .font(l.font(11.5, 450.0))
                        .color(l.muted)
                        .shrink_by(0.0),
                )
                .child(icon(&icons::CHEVRON_RIGHT, 12.0).color(l.muted.alpha(0.85)).shrink_by(0.0));

            inner = inner.child(data_row);
        }
        Step::SiteData => {
            inner = inner.child(el().w_full().h(1.0).fill(l.line));

            let back_btn = row()
                .key("site-data-back")
                .role("button")
                .label("Back")
                .focusable(true)
                .press_on_return()
                .h(28.0)
                .px(8.0)
                .mt(8.0)
                .mb(10.0)
                .gap(4.0)
                .center_y()
                .radius(7.0)
                .fill(subtle_bg)
                .hover_fill(hover_bg)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    if let Some(st) = &mut s.site_info {
                        st.step = Step::Overview;
                        st.error = None;
                    }
                    tx.focus_when_shown("site-data-row", tx.focus_visible());
                    tx.animated();
                })
                .child(icon(&icons::CHEVRON_LEFT, 12.0).color(l.ink))
                .child(text("Back").font(l.font(12.0, 500.0)).color(l.ink));

            inner = inner
                .child(row().w_full().px(3.0).child(back_btn))
                .child(
                    text(data_heading(info))
                        .key("site-data-heading")
                        .font(l.font(13.0, 600.0))
                        .color(l.ink)
                        .px(3.0),
                )
                .child(
                    text(data_detail_copy(info))
                        .key("site-data-detail")
                        .font(l.font(12.0, 450.0).lh(18.0))
                        .color(l.muted)
                        .wrap()
                        .w_full()
                        .px(3.0)
                        .pt(6.0)
                        .pb(10.0),
                );

            if let Some(err) = &info.error {
                inner = inner.child(
                    text(err.clone())
                        .key("site-data-error")
                        .role("alert")
                        .font(l.font(11.5, 480.0).lh(16.0))
                        .color(danger_fg)
                        .wrap()
                        .w_full()
                        .px(3.0)
                        .pb(8.0),
                );
            }

            if !info.cleared {
                let enabled = can_clear_data(info);
                let label = if info.clearing { "Clearing…" } else { "Clear site data" };
                let mut clear_btn = row()
                    .key("site-data-clear")
                    .role("button")
                    .label("Clear site data")
                    .aria_disabled(!enabled)
                    .focusable(enabled)
                    .press_on_return()
                    .h(32.0)
                    .px(10.0)
                    .mb(6.0)
                    .center_y()
                    .radius(7.0)
                    .fill(danger_bg)
                    .child(text(label).font(l.font(12.0, 520.0)).color(danger_fg));
                if enabled {
                    clear_btn = clear_btn
                        .hover_fill(danger_hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|s: &mut State, tx: &mut rune::Tx| s.clear_site_data(tx));
                } else {
                    clear_btn = clear_btn.opacity(0.45);
                }
                inner = inner.child(row().w_full().px(3.0).child(clear_btn));
            }
        }
    }

    let scroll = col()
        .key("site-info-scroll")
        .w_full()
        .max_h(max_panel_h)
        .clip_rounded(panel_r)
        .scroll(ScrollSpec::default())
        .child(inner);

    let mut card = col()
        .key("site-info")
        .role("dialog")
        .label("Site information")
        .pin(Some(PANEL_INSET_X), Some(panel_top), Some(PANEL_INSET_X), None)
        .radius(panel_r)
        .fill(l.surface)
        .on_background_press(|_: &mut State| {})
        .transition(if reduced_motion {
            Transition::none()
        } else {
            Transition::offset(0.0, -5.0).combined(Transition::opacity())
        })
        .child(scroll);

    card = if l.dark {
        card.edge(l.border_notice).shadow(8.0, 24.0, Color::BLACK.alpha(0.45))
    } else {
        card.border(1.0, Color::BLACK.alpha(0.075))
            .shadow(6.0, 18.0, color("#172331").alpha(0.07))
            .shadow(1.0, 3.0, color("#172331").alpha(0.05))
    };
    Some(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_formatting_is_compact_and_accurate() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(24 * 1024), "24 KB");
        assert_eq!(format_bytes(2_516_582), "2.4 MB");
        assert_eq!(format_bytes(1_610_612_736), "1.5 GB");
    }

    #[test]
    fn summary_and_detail_never_fake_counts() {
        let base = SiteInfo {
            tab: TabId(1),
            origin: "https://fieldwork.press".into(),
            url: "https://fieldwork.press/".into(),
            host: "fieldwork.press".into(),
            private: false,
            secure: true,
            req: 1,
            step: Step::Overview,
            open_perm: None,
            opt_sel: 0,
            permissions: Some(SitePermissions::default()),
            cookies: None,
            storage_bytes: None,
            clearing: false,
            cleared: false,
            error: None,
            space: None,
        };
        assert_eq!(data_row_summary(&base), "Checking…");

        let unavail = SiteInfo { cookies: Some(None), storage_bytes: Some(None), ..base.clone() };
        assert_eq!(data_row_summary(&unavail), "Unavailable");
        assert!(!can_clear_data(&unavail));

        let cookies_only = SiteInfo { cookies: Some(Some(3)), storage_bytes: Some(Some(0)), ..base.clone() };
        assert_eq!(data_row_summary(&cookies_only), "3 cookies");
        assert!(data_detail_copy(&cookies_only).contains("3 cookies on your Mac"));

        let priv_bytes = SiteInfo { private: true, cookies: Some(Some(1)), storage_bytes: Some(Some(2_516_582)), ..base.clone() };
        assert_eq!(data_row_summary(&priv_bytes), "2.4 MB");
        assert!(data_detail_copy(&priv_bytes).contains("in this private session"));

        // A page in a Space's own jar names it: its cookies are that Space's alone.
        let work = SiteInfo { space: Some("Work".into()), cookies: Some(Some(3)), storage_bytes: Some(Some(0)), ..base.clone() };
        assert_eq!(data_heading(&work), "Site data in Work");
        assert!(data_detail_copy(&work).contains("3 cookies in Work"));
        assert_eq!(data_heading(&SiteInfo { private: true, ..work.clone() }), "Cookies and site data");

        let cleared = SiteInfo { cleared: true, cookies: Some(Some(0)), storage_bytes: Some(Some(0)), ..base };
        assert_eq!(data_row_summary(&cleared), "None");
        assert_eq!(data_detail_copy(&cleared), "No site data stored.");
        assert!(!can_clear_data(&cleared));
    }
}
