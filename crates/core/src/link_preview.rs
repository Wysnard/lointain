//! URL/site parsing and link-routing rules for Lointain's native Link Preview and external
//! lightweight browser window.
//!
//! ## Routing policy
//! - **Pinned tabs** (`SourceTabKind::Pinned`): ordinary user link clicks to another website
//!   automatically open in Link Preview; same-website links navigate normally.
//! - **Regular and kept/preserved tabs** (`SourceTabKind::Regular`, `SourceTabKind::Kept`):
//!   always retain normal browser navigation, even for outbound links.
//! - **Shift+click** on any web (`http`/`https`) link in any tab forces Link Preview (unless
//!   paired with Command, Option/Alt, Control, or middle-click).
//! - **Context menu `"Preview link"`** on any web link opens Link Preview in any tab.
//! - **Preserved browser behaviours** (never hijacked into Link Preview):
//!   - Explicit new-tab gestures (Cmd+click, Cmd+Shift+click, middle-click, `NewBackgroundTab`,
//!     or `NewForegroundTab` with modifier keys).
//!   - Sized / auth popups (`NavigationDisposition::NewPopup`).
//!   - Server or client redirects (`is_redirect`) and non-user-gesture navigations.
//!   - Form submissions (`!is_link_transition` or non-GET/HEAD requests).
//!   - SPA blank/loading placeholders (`about:blank`, `loading.html`, etc.).
//!   - Non-web URLs (`mailto:`, `tel:`, `javascript:`, `blob:`, `data:`, `file:`, `chrome:`,
//!     `lointain:`, `about:`, custom app schemes).
//!
//! ## External macOS Open URL routing
//! - `http://` and `https://` links delivered by other macOS apps via system Open URL (`GURL` /
//!   `application:openURLs:`) route to [`ExternalUrlRoute::LightweightWindow`].
//! - Non-web URLs (such as `file://` PDFs from Finder "Open With" or `lointain://`) keep
//!   [`ExternalUrlRoute::NormalTab`].
//!
//! ## Site-identity edge cases
//! - **Scheme upgrades:** `http://example.com` and `https://example.com` share the same site
//!   (`example.com`), so an HTTP→HTTPS link inside a pinned site navigates normally.
//! - **Subdomains & `www.`:** `www.example.com`, `docs.example.com`, and `example.com` share the
//!   registrable domain `example.com` (same site).
//! - **Multi-part public suffixes:** common two-level ccTLD/gTLD suffixes (e.g. `co.uk`,
//!   `com.au`, `co.jp`) and multi-tenant hosting suffixes (e.g. `github.io`, `vercel.app`,
//!   `substack.com`, `notion.site`) require one additional label, so `a.co.uk` vs `b.co.uk` and
//!   `alice.github.io` vs `bob.github.io` are treated as different websites.
//! - **IP addresses & `localhost`:** compared by exact normalized IP/host (never truncated to
//!   two labels). IPv6 addresses keep bracketed lowercase form.
//! - **Ports:** ignored in site comparison (standard schemeless same-site), while non-default
//!   ports are preserved in [`display_host`] when present on `localhost`/IPs or custom ports.
//! - **Authority spoofing / malformed URLs:** `\` terminates authority per WHATWG URL parsing,
//!   userinfo (`user:pass@`) is stripped before host extraction, and control characters or empty
//!   hosts are rejected as non-web URLs.

use crate::model::{Placement, Section, Space, TabId};

/// Parsed components of an `http://` or `https://` web URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedWebUrl {
    /// Lowercase scheme: `"http"` or `"https"`.
    pub scheme: String,
    /// Normalized lowercase host (trailing DNS dot stripped; IPv6 kept bracketed).
    pub host: String,
    /// Optional explicit port.
    pub port: Option<u16>,
    /// True when `host` is an IPv4 or bracketed IPv6 literal.
    pub is_ip: bool,
}

/// Parses an `http://` or `https://` URL, rejecting non-web schemes, control characters, empty
/// hosts, and malformed ports.
pub fn parse_web_url(raw: &str) -> Option<ParsedWebUrl> {
    let s = raw.trim();
    if s.is_empty() || s.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return None;
    }
    let (scheme_raw, rest) = s.split_once("://")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    // WHATWG URL: '/', '?', '#', or '\\' terminate the authority component.
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    if authority.is_empty() || authority.chars().any(|c| crate::url::is_bidi_control(c) || matches!(c, '\u{200B}'..='\u{200D}' | '\u{FEFF}')) {
        return None;
    }
    // Strip optional userinfo (`user:pass@host`).
    let hostport = match authority.rsplit_once('@') {
        Some((_, hp)) => hp,
        None => authority,
    };
    if hostport.is_empty() {
        return None;
    }

    let (host, port, is_ip) = if hostport.starts_with('[') {
        // Bracketed IPv6 literal: `[::1]` or `[2001:db8::1]:8080`.
        let close = hostport.find(']')?;
        let inner = &hostport[1..close];
        if inner.is_empty() || !inner.contains(':') || !inner.bytes().all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.') {
            return None;
        }
        let after = &hostport[close + 1..];
        let port = parse_optional_port(after)?;
        (format!("[{}]", inner.to_ascii_lowercase()), port, true)
    } else {
        let (h, port) = match hostport.rsplit_once(':') {
            Some((h, p)) => (h, Some(parse_port_digits(p)?)),
            None => (hostport, None),
        };
        let norm = h.trim_end_matches('.').to_ascii_lowercase();
        if norm.is_empty() || norm.starts_with('.') || norm.contains("..") {
            return None;
        }
        // Reject whitespace or obviously invalid host delimiters.
        if norm.bytes().any(|b| b.is_ascii_whitespace() || matches!(b, b'<' | b'>' | b'"' | b'`' | b'{' | b'}' | b'|' | b'^')) {
            return None;
        }
        let ipv4 = is_ipv4(&norm);
        (norm, port, ipv4)
    };

    Some(ParsedWebUrl { scheme, host, port, is_ip })
}

fn parse_optional_port(after: &str) -> Option<Option<u16>> {
    if after.is_empty() {
        return Some(None);
    }
    let digits = after.strip_prefix(':')?;
    Some(Some(parse_port_digits(digits)?))
}

fn parse_port_digits(digits: &str) -> Option<u16> {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u16>().ok()
}

fn is_ipv4(s: &str) -> bool {
    let mut count = 0usize;
    for part in s.split('.') {
        count += 1;
        if part.is_empty() || part.len() > 3 || part.parse::<u8>().is_err() {
            return false;
        }
    }
    count == 4
}

/// True when `url` is a valid `http://` or `https://` web URL eligible for Link Preview.
pub fn is_web_url(url: &str) -> bool {
    parse_web_url(url).is_some()
}

/// Compact host label for the Link Preview / lightweight external window header.
/// Strips a leading `www.` and appends non-default ports (e.g. `localhost:3000`).
pub fn display_host(url: &str) -> String {
    let Some(parsed) = parse_web_url(url) else {
        return crate::url::display(url);
    };
    let host = parsed.host.strip_prefix("www.").filter(|h| !h.is_empty()).unwrap_or(&parsed.host);
    let default_port = match parsed.scheme.as_str() {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    };
    match parsed.port {
        Some(p) if Some(p) != default_port => format!("{host}:{p}"),
        _ => host.to_string(),
    }
}

/// Registrable site identity (eTLD+1) for a valid `http://` or `https://` URL.
///
/// Two URLs with the same [`site_key`] belong to the same website.
pub fn site_key(url: &str) -> Option<String> {
    let parsed = parse_web_url(url)?;
    if parsed.is_ip || parsed.host == "localhost" {
        return Some(parsed.host);
    }
    let labels: Vec<&str> = parsed.host.split('.').filter(|l| !l.is_empty()).collect();
    if labels.len() <= 2 {
        return Some(parsed.host);
    }
    let last2 = format!("{}.{}", labels[labels.len() - 2], labels[labels.len() - 1]);
    if is_multi_part_public_suffix(&last2) {
        Some(format!("{}.{}", labels[labels.len() - 3], last2))
    } else {
        Some(last2)
    }
}

/// True when both `source_url` and `target_url` are valid web URLs belonging to the same website.
pub fn same_site(source_url: &str, target_url: &str) -> bool {
    match (site_key(source_url), site_key(target_url)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Common 2-label ICANN public suffixes and multi-tenant hosting suffixes (PSL) where two labels
/// alone are not a registrable site.
fn is_multi_part_public_suffix(suffix: &str) -> bool {
    matches!(
        suffix,
        // Country-code 2-level public suffixes
        "co.uk" | "org.uk" | "ac.uk" | "gov.uk" | "me.uk" | "net.uk" | "sch.uk" | "nhs.uk" | "police.uk"
        | "com.au" | "net.au" | "org.au" | "edu.au" | "gov.au" | "asn.au" | "id.au"
        | "co.nz" | "net.nz" | "org.nz" | "govt.nz" | "ac.nz" | "school.nz"
        | "co.jp" | "ne.jp" | "or.jp" | "go.jp" | "ac.jp" | "ed.jp" | "gr.jp" | "lg.jp"
        | "com.br" | "net.br" | "org.br" | "gov.br" | "edu.br"
        | "com.cn" | "net.cn" | "org.cn" | "gov.cn" | "edu.cn"
        | "com.tw" | "org.tw" | "gov.tw" | "edu.tw" | "net.tw"
        | "com.hk" | "org.hk" | "gov.hk" | "edu.hk" | "net.hk"
        | "com.sg" | "org.sg" | "gov.sg" | "edu.sg" | "net.sg"
        | "co.kr" | "or.kr" | "go.kr" | "ac.kr" | "ne.kr"
        | "co.in" | "net.in" | "org.in" | "gov.in" | "ac.in" | "edu.in"
        | "co.za" | "org.za" | "gov.za" | "ac.za" | "net.za"
        | "co.il" | "org.il" | "gov.il" | "ac.il" | "net.il"
        | "com.mx" | "org.mx" | "gob.mx" | "edu.mx" | "net.mx"
        | "com.ar" | "org.ar" | "gob.ar" | "edu.ar" | "net.ar"
        | "com.tr" | "org.tr" | "gov.tr" | "edu.tr" | "net.tr"
        | "com.ua" | "org.ua" | "gov.ua" | "net.ua"
        | "com.pl" | "org.pl" | "gov.pl" | "net.pl"
        | "com.es" | "org.es" | "gob.es" | "edu.es"
        | "co.id" | "or.id" | "go.id" | "ac.id"
        | "co.th" | "or.th" | "go.th" | "ac.th"
        | "com.my" | "org.my" | "gov.my" | "edu.my"
        | "com.ph" | "org.ph" | "gov.ph" | "edu.ph"
        | "com.vn" | "org.vn" | "gov.vn" | "edu.vn"
        | "com.co" | "org.co" | "gov.co" | "edu.co"
        | "com.pe" | "org.pe" | "gob.pe" | "edu.pe"
        | "com.sa" | "org.sa" | "gov.sa"
        | "com.eg" | "org.eg" | "gov.eg"
        | "com.ng" | "org.ng" | "gov.ng"
        | "co.ke" | "or.ke" | "go.ke"
        | "eu.org"
        // Multi-tenant hosting platforms (PSL private section)
        | "github.io" | "gitlab.io" | "vercel.app" | "netlify.app" | "pages.dev"
        | "web.app" | "firebaseapp.com" | "herokuapp.com" | "fly.dev" | "onrender.com"
        | "workers.dev" | "substack.com" | "notion.site" | "blogspot.com" | "wordpress.com"
        | "tumblr.com" | "appspot.com" | "cloudfront.net" | "azurewebsites.net"
    )
}

/// Which sidebar tier the originating tab lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceTabKind {
    /// Space-local pinned tile at the top of the sidebar (`Placement::Pinned`).
    Pinned,
    /// Kept/preserved link (loose kept or inside a kept folder).
    Kept,
    /// Regular tab (loose regular or inside a regular folder).
    Regular,
}

impl SourceTabKind {
    /// Classifies `tab` inside `space`.
    pub fn of(space: &Space, tab: TabId) -> Self {
        match space.placement_of(tab).map(|(p, _)| p) {
            Some(Placement::Pinned) => Self::Pinned,
            Some(Placement::Kept) => Self::Kept,
            Some(Placement::Folder(fid)) => {
                if space.folder(fid).is_some_and(|f| f.section == Section::Kept) {
                    Self::Kept
                } else {
                    Self::Regular
                }
            }
            _ => Self::Regular,
        }
    }
}

/// Keyboard / pointer modifiers held at the moment of a link click.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClickModifiers {
    pub shift: bool,
    pub cmd: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub middle: bool,
}

impl ClickModifiers {
    /// True when Shift is the sole modifier held (no Cmd, Option/Alt, Ctrl, or middle-click).
    pub fn is_shift_only(self) -> bool {
        self.shift && !self.cmd && !self.alt && !self.ctrl && !self.middle
    }

    /// True when no navigation modifier keys or middle button are held.
    pub fn is_plain(self) -> bool {
        !self.shift && !self.cmd && !self.alt && !self.ctrl && !self.middle
    }
}

/// High-level navigation disposition mapped from Chromium/CEF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationDisposition {
    CurrentTab,
    NewForegroundTab,
    NewBackgroundTab,
    NewWindow,
    NewPopup,
    Other,
}

/// All inputs needed to decide whether a link interaction should open Link Preview or follow
/// normal browser navigation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRequest<'a> {
    pub source_kind: SourceTabKind,
    pub source_url: &'a str,
    pub target_url: &'a str,
    pub disposition: NavigationDisposition,
    pub modifiers: ClickModifiers,
    pub user_gesture: bool,
    pub is_redirect: bool,
    pub is_link_transition: bool,
    pub is_get_or_head: bool,
    pub is_main_frame: bool,
    pub is_spa_placeholder: bool,
    pub from_context_menu: bool,
}

/// Outcome of routing a link interaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkRoute {
    /// Keep normal browser behavior (in-place navigation, new tab, popup, download, etc.).
    Normal,
    /// Open in Lointain's floating Link Preview above the originating content.
    Preview,
}

/// Pure routing function for every link click, Shift+click, `<a target="_blank">`, and context
/// menu `"Preview link"` request.
pub fn route_link(req: &LinkRequest<'_>) -> LinkRoute {
    // Only valid http(s) web URLs can open Link Preview.
    if !is_web_url(req.target_url) {
        return LinkRoute::Normal;
    }

    // Explicit context menu "Preview link" works on any web link in any tab.
    if req.from_context_menu {
        return LinkRoute::Preview;
    }

    // Never hijack subframes, non-user gestures, redirects, forms/POSTs, SPA placeholders, or
    // sized/auth popups.
    if !req.is_main_frame
        || !req.user_gesture
        || req.is_redirect
        || !req.is_link_transition
        || !req.is_get_or_head
        || req.is_spa_placeholder
        || req.disposition == NavigationDisposition::NewPopup
    {
        return LinkRoute::Normal;
    }

    // Never hijack explicit new-tab / background-tab / download / context modifiers.
    if req.modifiers.cmd || req.modifiers.alt || req.modifiers.ctrl || req.modifiers.middle {
        return LinkRoute::Normal;
    }
    if req.disposition == NavigationDisposition::NewBackgroundTab {
        return LinkRoute::Normal;
    }

    // Shift+click on any web link in any tab forces Link Preview.
    // On macOS Chromium, Shift+click typically arrives as `NewWindow` (or `CurrentTab` with Shift).
    if req.modifiers.is_shift_only()
        && matches!(
            req.disposition,
            NavigationDisposition::CurrentTab
                | NavigationDisposition::NewWindow
                | NavigationDisposition::NewForegroundTab
        )
    {
        return LinkRoute::Preview;
    }

    // Ordinary click (no modifiers) on a pinned tab: outbound links to another website open in
    // Link Preview; same-website links navigate normally. Regular and kept/preserved tabs always
    // retain normal browser behavior.
    if req.source_kind == SourceTabKind::Pinned
        && req.modifiers.is_plain()
        && matches!(
            req.disposition,
            NavigationDisposition::CurrentTab | NavigationDisposition::NewForegroundTab
        )
        && !same_site(req.source_url, req.target_url)
    {
        return LinkRoute::Preview;
    }

    LinkRoute::Normal
}

/// Routing decision for a URL delivered by another macOS app via system Open URL (`GURL` /
/// `application:openURLs:`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalUrlRoute {
    /// Open in Lointain's separate lightweight browser window with restrained header + Open in tab.
    LightweightWindow,
    /// Open as a normal tab in the main browser window (e.g. `file://` PDFs from Finder).
    NormalTab,
}

/// Routes an external macOS Open URL event.
pub fn route_external_url(url: &str) -> ExternalUrlRoute {
    if is_web_url(url) {
        ExternalUrlRoute::LightweightWindow
    } else {
        ExternalUrlRoute::NormalTab
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_click<'a>(source_kind: SourceTabKind, source_url: &'a str, target_url: &'a str) -> LinkRequest<'a> {
        LinkRequest {
            source_kind,
            source_url,
            target_url,
            disposition: NavigationDisposition::CurrentTab,
            modifiers: ClickModifiers::default(),
            user_gesture: true,
            is_redirect: false,
            is_link_transition: true,
            is_get_or_head: true,
            is_main_frame: true,
            is_spa_placeholder: false,
            from_context_menu: false,
        }
    }

    #[test]
    fn parses_web_urls_and_rejects_non_web_or_malformed() {
        let u = parse_web_url("https://www.ValGardena.it:443/en/seceda?a=1#top").unwrap();
        assert_eq!(u.scheme, "https");
        assert_eq!(u.host, "www.valgardena.it");
        assert_eq!(u.port, Some(443));
        assert!(!u.is_ip);
        assert_eq!(display_host("https://www.ValGardena.it:443/en/seceda"), "valgardena.it");
        assert_eq!(display_host("http://localhost:3000/app"), "localhost:3000");
        assert_eq!(display_host("http://[::1]:8080/test"), "[::1]:8080");

        // Userinfo and backslash authority termination
        assert_eq!(site_key("https://user:pass@sub.example.com/path").as_deref(), Some("example.com"));
        assert_eq!(site_key("https://evil.com\\@trusted.com/").as_deref(), Some("evil.com"));

        // Bidi overrides and zero-width characters: refused in a host and never shown, fine in a path
        let rlo = "https://\u{202E}moc.elppa.evil.com/login";
        assert!(parse_web_url(rlo).is_none());
        assert!(!display_host(rlo).contains('\u{202E}'), "{:?}", display_host(rlo));
        assert!(parse_web_url("https://ev\u{200B}il.com/").is_none());
        assert!(is_web_url("https://example.com/\u{202E}file"));

        // Non-web schemes are rejected
        for bad in [
            "mailto:hello@example.com",
            "tel:+15551234",
            "javascript:void(0)",
            "blob:https://example.com/1234",
            "data:text/html,<h1>Hi</h1>",
            "file:///Users/me/report.pdf",
            "chrome://version",
            "lointain://settings",
            "about:blank",
            "slack://open",
            "https:///no-host",
            "https://example.com:99999/badport",
            "https://bad host.com/",
            "https://example.com/\nnewline",
        ] {
            assert!(!is_web_url(bad), "should reject {bad}");
        }
    }

    #[test]
    fn same_site_handles_subdomains_public_suffixes_ips_and_schemes() {
        // Same website
        assert!(same_site("https://mail.google.com/mail", "https://docs.google.com/doc"));
        assert!(same_site("http://example.com/a", "https://www.example.com/b"));
        assert!(same_site("https://news.bbc.co.uk/story", "https://www.bbc.co.uk/sport"));
        assert!(same_site("http://localhost:3000/a", "http://localhost:3000/b"));
        assert!(same_site("http://127.0.0.1:8000/a", "http://127.0.0.1:8000/b"));
        assert!(same_site("http://[::1]:8080/a", "http://[::1]:8080/b"));
        assert!(same_site("https://example.com./a", "https://example.com/b"));

        // Different websites
        assert!(!same_site("https://fieldnotes.travel/alps", "https://valgardena.it/seceda"));
        assert!(!same_site("https://foo.co.uk/", "https://bar.co.uk/"));
        assert!(!same_site("https://alice.github.io/blog", "https://bob.github.io/docs"));
        assert!(!same_site("https://app1.vercel.app/", "https://app2.vercel.app/"));
        assert!(!same_site("http://127.0.0.1/", "http://192.168.1.1/"));
        assert!(!same_site("http://localhost/", "https://example.com/"));

        // Lookalikes
        for url in [
            "https://chromewebstore.google.com.evil.example/",
            "https://chromewebstore.google.com@evil.example/",
            "https://evil.example\\@chromewebstore.google.com/",
            "https://accounts.google.com.evil.example/login",
        ] {
            assert!(!same_site(url, "https://chromewebstore.google.com/"), "{url}");
        }
    }

    #[test]
    fn pinned_tab_routes_outbound_to_preview_and_same_site_normally() {
        let outbound = plain_click(SourceTabKind::Pinned, "https://fieldnotes.travel/alps", "https://valgardena.it/seceda");
        assert_eq!(route_link(&outbound), LinkRoute::Preview);

        // target="_blank" plain click on a pinned tab also previews outbound links
        let blank_outbound = LinkRequest { disposition: NavigationDisposition::NewForegroundTab, ..outbound.clone() };
        assert_eq!(route_link(&blank_outbound), LinkRoute::Preview);

        // Same-site navigation in a pinned tab navigates normally
        let same = plain_click(SourceTabKind::Pinned, "https://fieldnotes.travel/alps", "https://blog.fieldnotes.travel/dolomites");
        assert_eq!(route_link(&same), LinkRoute::Normal);
    }

    #[test]
    fn regular_and_kept_tabs_never_auto_preview_outbound_links() {
        let regular = plain_click(SourceTabKind::Regular, "https://fieldnotes.travel/alps", "https://valgardena.it/seceda");
        assert_eq!(route_link(&regular), LinkRoute::Normal);

        let kept = plain_click(SourceTabKind::Kept, "https://fieldnotes.travel/alps", "https://valgardena.it/seceda");
        assert_eq!(route_link(&kept), LinkRoute::Normal);
    }

    #[test]
    fn shift_click_and_context_menu_force_preview_in_any_tab() {
        for kind in [SourceTabKind::Pinned, SourceTabKind::Kept, SourceTabKind::Regular] {
            // Shift+click on same-site or cross-site link (arrives as NewWindow or CurrentTab)
            let mut shift_win = plain_click(kind, "https://example.com/a", "https://example.com/b");
            shift_win.disposition = NavigationDisposition::NewWindow;
            shift_win.modifiers.shift = true;
            assert_eq!(route_link(&shift_win), LinkRoute::Preview);

            // Context menu "Preview link"
            let mut ctx = plain_click(kind, "https://example.com/a", "https://example.com/b");
            ctx.from_context_menu = true;
            assert_eq!(route_link(&ctx), LinkRoute::Preview);
        }
    }

    #[test]
    fn preserves_modifiers_redirects_forms_popups_and_non_web_urls() {
        let base = plain_click(SourceTabKind::Pinned, "https://fieldnotes.travel/alps", "https://valgardena.it/seceda");

        // Cmd+click, Cmd+Shift+click, Alt+click, Ctrl+click, Middle-click
        let mut cmd = base.clone();
        cmd.modifiers.cmd = true;
        cmd.disposition = NavigationDisposition::NewBackgroundTab;
        assert_eq!(route_link(&cmd), LinkRoute::Normal);

        let mut cmd_shift = base.clone();
        cmd_shift.modifiers.cmd = true;
        cmd_shift.modifiers.shift = true;
        cmd_shift.disposition = NavigationDisposition::NewForegroundTab;
        assert_eq!(route_link(&cmd_shift), LinkRoute::Normal);

        let mut alt = base.clone();
        alt.modifiers.alt = true;
        assert_eq!(route_link(&alt), LinkRoute::Normal);

        let mut middle = base.clone();
        middle.modifiers.middle = true;
        middle.disposition = NavigationDisposition::NewBackgroundTab;
        assert_eq!(route_link(&middle), LinkRoute::Normal);

        // Redirects, non-user gestures, forms, auth popups, subframes, SPA placeholders
        assert_eq!(route_link(&LinkRequest { is_redirect: true, ..base.clone() }), LinkRoute::Normal);
        assert_eq!(route_link(&LinkRequest { user_gesture: false, ..base.clone() }), LinkRoute::Normal);
        assert_eq!(route_link(&LinkRequest { is_link_transition: false, ..base.clone() }), LinkRoute::Normal);
        assert_eq!(route_link(&LinkRequest { is_get_or_head: false, ..base.clone() }), LinkRoute::Normal);
        assert_eq!(route_link(&LinkRequest { disposition: NavigationDisposition::NewPopup, ..base.clone() }), LinkRoute::Normal);
        assert_eq!(route_link(&LinkRequest { is_main_frame: false, ..base.clone() }), LinkRoute::Normal);
        assert_eq!(route_link(&LinkRequest { is_spa_placeholder: true, ..base.clone() }), LinkRoute::Normal);

        // Non-web URLs (even with Shift or context menu)
        let mut mailto = plain_click(SourceTabKind::Pinned, "https://fieldnotes.travel", "mailto:hi@valgardena.it");
        mailto.modifiers.shift = true;
        assert_eq!(route_link(&mailto), LinkRoute::Normal);
        mailto.from_context_menu = true;
        assert_eq!(route_link(&mailto), LinkRoute::Normal);
    }

    #[test]
    fn external_url_routing_separates_http_from_file_and_internal() {
        assert_eq!(route_external_url("https://valgardena.it/seceda"), ExternalUrlRoute::LightweightWindow);
        assert_eq!(route_external_url("http://example.com/news"), ExternalUrlRoute::LightweightWindow);
        assert_eq!(route_external_url("file:///Users/me/Report.pdf"), ExternalUrlRoute::NormalTab);
        assert_eq!(route_external_url("lointain://settings"), ExternalUrlRoute::NormalTab);
        assert_eq!(route_external_url("mailto:hi@example.com"), ExternalUrlRoute::NormalTab);
    }
}
