//! What the user typed: a URL to open or words to search.

/// Lointain's built-in native Settings tab URL.
pub const SETTINGS_URL: &str = "lointain://settings";

/// Lointain's built-in native History tab URL.
pub const HISTORY_URL: &str = "lointain://history";

/// Lointain's former Extensions tab. Like `chrome://extensions`, it now leads to Settings →
/// Extensions ([`is_extensions`]), and no tab keeps it.
pub const EXTENSIONS_URL: &str = "lointain://extensions";

/// True when `url` names Lointain's native Settings tab (`lointain://settings` with optional `/`,
/// a section, `?…`, or `#…`: `lointain://settings/extensions?id=…`).
pub fn is_settings(url: &str) -> bool {
    let t = url.trim();
    let base = t.split(['?', '#']).next().unwrap_or(t).trim_end_matches('/');
    let base = match base.get(..SETTINGS_URL.len()) {
        Some(head) if head.eq_ignore_ascii_case(SETTINGS_URL) => &base[SETTINGS_URL.len()..],
        _ => return false,
    };
    base.is_empty() || (base.starts_with('/') && !base[1..].contains('/'))
}

/// The section a Settings address names (`lointain://settings/extensions` is `extensions`),
/// lowercase, and the `?id=` it carries. `None` for the plain address or any other.
pub fn settings_target(url: &str) -> Option<(String, Option<String>)> {
    if !is_settings(url) {
        return None;
    }
    let t = url.trim();
    let (base, query) = match t.split_once('?') {
        Some((b, q)) => (b, q.split('#').next().unwrap_or(q)),
        None => (t.split('#').next().unwrap_or(t), ""),
    };
    let section = base.trim_end_matches('/').get(SETTINGS_URL.len() + 1..).filter(|s| !s.is_empty())?.to_ascii_lowercase();
    let id = query.split('&').filter_map(|kv| kv.split_once('=')).find(|(k, _)| *k == "id").map(|(_, v)| v.to_string()).filter(|v| !v.is_empty());
    Some((section, id))
}

/// True when `url` names Lointain's native History tab (`lointain://history` with optional `/`, `?…`, or `#…`).
pub fn is_history(url: &str) -> bool {
    let t = url.trim();
    let base = t.split(['?', '#']).next().unwrap_or(t).trim_end_matches('/');
    base.eq_ignore_ascii_case(HISTORY_URL)
}

/// True when `url` is an extension manager's address (`chrome://extensions`,
/// `lointain://extensions`, with `?id=` and the like): it opens Settings → Extensions, the one
/// extension manager, never Chromium's page. See [`crate::ext_manage::manager_target`].
pub fn is_extensions(url: &str) -> bool {
    crate::ext_manage::manager_target(url).is_some()
}

/// True when `url` is a built-in native Rune tab (never creating a Chromium process).
pub fn is_native(url: &str) -> bool {
    is_settings(url) || is_history(url)
}

/// True when `s` starts with `prefix`, ignoring ASCII case, without lowercasing a copy.
fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// True when `url` uses Lointain's internal `lointain://` scheme.
pub fn is_internal(url: &str) -> bool {
    starts_with_ci(url.trim(), "lointain://")
}

/// True when `url` uses the `file://` scheme.
pub fn is_file(url: &str) -> bool {
    starts_with_ci(url.trim(), "file://")
}

/// Extracts the path component of a URL (stripping scheme/host, query, and fragment).
fn url_path(url: &str) -> &str {
    let t = url.trim();
    let without_qf = t.split(['?', '#']).next().unwrap_or(t);
    match without_qf.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("file") => rest,
        Some((_, rest)) => rest.split_once('/').map(|(_, p)| p).unwrap_or(""),
        None => without_qf,
    }
}

/// True when `url`'s path (ignoring query and fragment) ends with `.pdf`.
pub fn is_pdf_url(url: &str) -> bool {
    is_pdf_path(url_path(url))
}

/// True when a local path or file name ends with `.pdf` (case-insensitive) and has a non-empty stem.
pub fn is_pdf_path(path: &str) -> bool {
    let name = path.trim().rsplit('/').next().unwrap_or("");
    name.len() > 4 && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".pdf")
}

/// Appends `#navpanes=0` to a PDF URL that has no fragment yet, so Chromium's dark thumbnail
/// rail starts collapsed beside Lointain's sidebar (the viewer's menu button still toggles it).
/// Preserves any existing `#page=…` or other fragment unchanged.
pub fn with_pdf_navpanes_hidden(url: &str) -> String {
    if is_pdf_url(url) && !url.contains('#') {
        format!("{url}#navpanes=0")
    } else {
        url.to_string()
    }
}

/// Strips Lointain's `#navpanes=0` viewer fragment from a PDF URL so copied links, ⌘L edit
/// text, and history entries stay clean. Other fragments (such as `#page=3`) are preserved.
pub fn strip_pdf_navpanes(url: &str) -> String {
    if is_pdf_url(url)
        && let Some(clean) = url.strip_suffix("#navpanes=0")
    {
        clean.to_string()
    } else {
        url.to_string()
    }
}

/// Turns an absolute POSIX path (`/Users/me/Q4 Report.pdf`) into a percent-encoded `file://` URL.
/// Returns `None` for empty or non-absolute paths. If the path has no whitespace and already
/// contains valid `%XX` escapes (e.g. pasted from a URL), those escapes are preserved without
/// double-encoding.
pub fn file_url_from_path(path: &str) -> Option<String> {
    let p = path.trim();
    if !p.starts_with('/') || p.contains('\n') || p.contains('\r') || p.contains('\0') {
        return None;
    }
    let preserve_escapes = !p.contains(char::is_whitespace);
    let bytes = p.as_bytes();
    let mut out = String::from("file://");
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if preserve_escapes
            && b == b'%'
            && i + 2 < bytes.len()
            && hex_val(bytes[i + 1]).is_some()
            && hex_val(bytes[i + 2]).is_some()
        {
            out.push('%');
            out.push(bytes[i + 1] as char);
            out.push(bytes[i + 2] as char);
            i += 3;
            continue;
        }
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
        i += 1;
    }
    Some(out)
}

/// Turns a `file://` URL back into a decoded POSIX path (`file:///Users/me/Q4%20Report.pdf` →
/// `Some("/Users/me/Q4 Report.pdf")`). Returns `None` for non-`file://` URLs or non-absolute paths.
pub fn file_path_from_url(url: &str) -> Option<String> {
    let t = url.trim();
    let without_qf = t.split(['?', '#']).next().unwrap_or(t);
    let (scheme, rest) = without_qf.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("file") {
        return None;
    }
    let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path_part.starts_with('/') {
        return None;
    }
    let decoded = percent_decode(path_part);
    (!decoded.contains('\0')).then_some(decoded)
}

/// Extracts and percent-decodes the final path segment (filename) of a URL, e.g.
/// `file:///Users/me/Q4%20Report.pdf` → `Some("Q4 Report.pdf")`.
pub fn decode_file_name(url: &str) -> Option<String> {
    let last = url_path(url).trim_end_matches('/').rsplit('/').next()?;
    if last.is_empty() {
        return None;
    }
    let decoded = percent_decode(last);
    (!decoded.is_empty()).then_some(decoded)
}

/// Extracts and percent-decodes the immediate parent folder name of a `file://` URL, e.g.
/// `file:///Users/me/Documents/Q4%20Report.pdf` → `Some("Documents")`.
pub fn decode_parent_dir(url: &str) -> Option<String> {
    let t = url.trim();
    let without_qf = t.split(['?', '#']).next().unwrap_or(t);
    let (scheme, rest) = without_qf.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("file") {
        return None;
    }
    let path = if rest.len() >= 9 && rest.as_bytes()[..9].eq_ignore_ascii_case(b"localhost") && rest.as_bytes().get(9) == Some(&b'/') {
        &rest[9..]
    } else {
        rest
    };
    let trimmed = path.trim_end_matches('/');
    let (parent_path, _) = trimmed.rsplit_once('/')?;
    let dir = parent_path.rsplit('/').next()?;
    if dir.is_empty() {
        return None;
    }
    let decoded = percent_decode(dir);
    (!decoded.is_empty()).then_some(decoded)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    Url(String),
    Search(String),
}

/// Reads typed input the way an address bar does.
/// - Has a scheme (`https://`, `chrome://`, `file://`, `about:`) → as is.
/// - Local absolute (`/…`) or home-relative (`~/…`) path → `file://…` (percent-encoded).
/// - `localhost`, an IPv4 address or `host.tld` with no spaces → `https://` added
///   (`http://` for localhost and IPs).
/// - Anything else → a search.
pub fn interpret(input: &str) -> Option<Typed> {
    // Only a `~/…` path reads `HOME`: not every key typed in the bar.
    let home = input.trim_start().starts_with("~/").then(|| std::env::var("HOME").ok()).flatten();
    interpret_with_home(input, home.as_deref())
}

/// Whether what is typed is an address or a path and nothing more. A web link with words after it
/// is not one ("https://… summarize this"), though Return still opens it ([`interpret`]); a path
/// may hold spaces.
pub fn is_address(input: &str) -> bool {
    let s = input.trim();
    let web = starts_with_ci(s, "http://") || starts_with_ci(s, "https://");
    !(web && s.contains(char::is_whitespace)) && matches!(interpret(s), Some(Typed::Url(_)))
}

/// Deterministic [`interpret`] with an explicit `HOME` directory for `~/…` paths.
pub fn interpret_with_home(input: &str, home: Option<&str>) -> Option<Typed> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    for scheme in ["http://", "https://", "chrome://", "lointain://", "file://", "chrome-extension://", "view-source:", "blob:"] {
        if starts_with_ci(s, scheme) {
            return Some(Typed::Url(s.into()));
        }
    }
    if starts_with_ci(s, "about:") {
        return Some(Typed::Url(s.into()));
    }
    if let Some(file_url) = local_path_to_file_url(s, home) {
        return Some(Typed::Url(file_url));
    }
    if s.contains(char::is_whitespace) {
        return Some(Typed::Search(s.into()));
    }
    let lower_full = s.to_lowercase();
    let host = lower_full.split(['/', '?', '#']).next().unwrap_or("");
    // A bracketed IPv6 address, with or without a port: [::1]:8080.
    if host.starts_with('[')
        && let Some(close) = host.find(']')
    {
        let inner = &host[1..close];
        let after = &host[close + 1..];
        let port_ok = after.is_empty() || after.strip_prefix(':').is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|n| n > 0));
        if port_ok && inner.contains(':') && inner.bytes().all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.') {
            return Some(Typed::Url(format!("http://{s}")));
        }
    }
    let host_no_port = host.split(':').next().unwrap_or("");
    if host_no_port == "localhost" || is_ipv4(host_no_port) {
        return Some(Typed::Url(format!("http://{s}")));
    }
    // A single word with a file's ending ("node.js", "main.rs") is a search, not a site;
    // with a path after it, it reads as an address.
    let file_like = !host.contains(':') && lower_full == host && FILE_ENDINGS.iter().any(|e| host_no_port.ends_with(&format!(".{e}")));
    if let Some((name, tld)) = host_no_port.rsplit_once('.')
        && !name.is_empty()
        && !file_like
        && tld.chars().count() >= 2
        && tld.chars().all(char::is_alphabetic)
        && host_no_port.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '.')
    {
        return Some(Typed::Url(format!("https://{s}")));
    }
    Some(Typed::Search(s.into()))
}

/// File endings that are not top-level domains ("node.js", "report.pdf"). Country domains that
/// double as endings (.rs, .py, .md) stay addresses.
const FILE_ENDINGS: [&str; 8] = ["js", "ts", "json", "txt", "toml", "html", "css", "pdf"];

/// Known macOS root folders whose paths are always local (never slash-prefixed searches),
/// even before a file extension is typed.
const MACOS_ROOTS: [&str; 6] = ["/Users/", "/Volumes/", "/private/", "/tmp/", "/Applications/", "/var/"];

/// Resolves an explicit local POSIX path (`/…`) or home path (`~/…`) to a `file://` URL.
/// Home paths (`~/…`) and known macOS root folders (`/Users/…`, `/tmp/…`, …) resolve even
/// without an extension so typing a folder path never leaks to the search engine; other
/// `/…` paths require a file extension so slash-prefixed searches like `/help` or `/r/rust`
/// stay web searches.
fn local_path_to_file_url(s: &str, home: Option<&str>) -> Option<String> {
    let (expanded, known_local) = if let Some(rest) = s.strip_prefix("~/") {
        if rest.is_empty() {
            return None;
        }
        let h = home?.trim().trim_end_matches('/');
        if !h.starts_with('/') {
            return None;
        }
        (format!("{h}/{rest}"), true)
    } else if s.starts_with('/') && s.len() > 1 && !s.starts_with("//") {
        let known = MACOS_ROOTS.iter().any(|r| s.starts_with(r));
        (s.to_string(), known)
    } else {
        return None;
    };
    if !known_local {
        let last = expanded.rsplit('/').next().unwrap_or("");
        let has_ext = last.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && !ext.is_empty() && ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric()));
        if !has_ext {
            return None;
        }
        // A single leading slash followed by prose ending in a dotted word ("/what is node.js") is a
        // search, not a root-level file; paths with spaces must sit inside a folder (/dir/My Doc.pdf).
        if expanded.contains(char::is_whitespace) && expanded.matches('/').count() < 2 {
            return None;
        }
    }
    file_url_from_path(&expanded)
}

fn is_ipv4(s: &str) -> bool {
    let mut parts = 0;
    for p in s.split('.') {
        parts += 1;
        if parts > 4 || p.is_empty() || p.len() > 3 || p.parse::<u8>().is_err() {
            return false;
        }
    }
    parts == 4
}

/// The search URL for `query` with the engine template (`{}` is replaced).
pub fn search_url(template: &str, query: &str) -> String {
    template.replace("{}", &encode(query))
}

fn encode(q: &str) -> String {
    let mut out = String::new();
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The host of a URL without `www.`, for labels.
pub fn host(url: &str) -> Option<String> {
    host_str(url).map(str::to_string)
}

/// True when `c` is a Unicode bidirectional override or isolate control character
/// (`U+202A..=U+202E`, `U+2066..=U+2069`) that could visually reverse a URL or host label.
/// Leaves ZWNJ (`U+200C`, Persian) and ZWJ (`U+200D`, emoji sequences) intact.
pub fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Strips at most one leading ASCII case-insensitive `"www."` prefix when the remaining host still
/// contains a dot (so `"www.com"` is preserved intact, `"WWW.example.com"` becomes `"example.com"`,
/// and `"www.www.example.com"` becomes `"www.example.com"`).
pub fn strip_www_ci(s: &str) -> &str {
    if s.len() > 4 && s.as_bytes()[..4].eq_ignore_ascii_case(b"www.") {
        let rest = &s[4..];
        let host_end = rest.find(['/', '\\', '?', '#', ':']).unwrap_or(rest.len());
        if rest[..host_end].contains('.') {
            return rest;
        }
    }
    s
}

/// [`host`], borrowed from `url`.
pub fn host_str(url: &str) -> Option<&str> {
    let rest = url.split_once("://").map(|(_, r)| r)?;
    // WHATWG URL: '/', '\\', '?', and '#' all terminate the authority component.
    let auth = rest.split(['/', '\\', '?', '#']).next()?;
    let hostport = auth.rsplit('@').next()?;
    let host = if hostport.starts_with('[') {
        let close = hostport.find(']')?;
        &hostport[..=close]
    } else {
        hostport.split(':').next()?
    };
    if host.is_empty() {
        return None;
    }
    Some(strip_www_ci(host))
}

/// A page that asks you to sign in, by its address: a sign-in host (`accounts.`, `login.`,
/// `signin.`, `auth.`, `sso.`, `id.`, `idp.`) or a sign-in path (`/login`, `/signin`,
/// `/sign-in`, `/log-in`, `/auth`, `/oauth`, `/authorize`, `/session/new`, `/sso`). Only http
/// and https pages. The sign-in hint (`jars.rs`) starts from it.
pub fn is_sign_in_page(url: &str) -> bool {
    let rest = if starts_with_ci(url, "https://") {
        &url[8..]
    } else if starts_with_ci(url, "http://") {
        &url[7..]
    } else {
        return false;
    };
    let lower = rest.to_ascii_lowercase();
    let auth_end = lower.find(['/', '\\', '?', '#']).unwrap_or(lower.len());
    let auth = &lower[..auth_end];
    let tail = &lower[auth_end..];
    let path = tail.strip_prefix('/').or_else(|| tail.strip_prefix('\\')).unwrap_or("");
    let host = auth.rsplit('@').next().unwrap_or(auth).split(':').next().unwrap_or(auth);
    if ["accounts.", "login.", "signin.", "auth.", "sso.", "id.", "idp."].iter().any(|p| host.starts_with(p)) {
        return true;
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    let words: Vec<&str> = path.split('/').filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| {
        matches!(*w, "login" | "signin" | "sign-in" | "sign_in" | "log-in" | "logon" | "auth" | "oauth" | "oauth2" | "authorize" | "sso")
            || w.starts_with("login.")
            || w.starts_with("signin.")
    }) || words.windows(2).any(|w| w == ["session", "new"])
}

/// [`display`], borrowed from `url`.
pub fn display_str(url: &str) -> &str {
    // Only strip embedded userinfo (`user:pass@host`) when the URL has a `://` authority so
    // non-authority schemes like `mailto:alice@example.com` and `javascript:alert('a@b')` stay whole.
    let rest = match url.split_once("://") {
        Some((_, r)) => {
            let auth_end = r.find(['/', '\\', '?', '#']).unwrap_or(r.len());
            match r[..auth_end].rfind('@') {
                Some(at) => &r[at + 1..],
                None => r,
            }
        }
        None => url,
    };
    strip_www_ci(rest).trim_end_matches('/')
}

/// A short form for display: host plus path, no scheme, no trailing slash, with userinfo,
/// ASCII control characters, and Unicode bidi overrides stripped.
pub fn display(url: &str) -> String {
    display_str(url)
        .chars()
        .filter(|&c| !c.is_control() && !is_bidi_control(c))
        .collect()
}

#[cfg(test)]
mod sign_in_tests {
    use super::is_sign_in_page;

    #[test]
    fn sign_in_pages_are_known_by_their_address() {
        for yes in [
            "https://github.com/login",
            "https://github.com/login?return_to=%2F",
            "https://accounts.google.com/v3/signin/identifier?continue=x",
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            "https://www.amazon.com/ap/signin?openid.pay=1",
            "https://app.example.com/users/sign-in",
            "https://gitlab.com/users/sign_in",
            "https://example.com/session/new",
            "HTTPS://example.com/login",
            "https://example.com/login.php",
        ] {
            assert!(is_sign_in_page(yes), "{yes}");
        }
        for no in [
            "https://github.com/",
            "https://github.com/anomalyco/rune",
            "https://example.com/blog/how-to-login-faster",
            "https://example.com/session/newsletter",
            "https://authors.example.com/",
            "lointain://settings",
            "file:///Users/me/login",
            "https://example.com/?q=login",
        ] {
            assert!(!is_sign_in_page(no), "{no}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_input_like_an_address_bar() {
        assert_eq!(interpret("wikipedia.org"), Some(Typed::Url("https://wikipedia.org".into())));
        assert_eq!(interpret("en.wikipedia.org/wiki/Rust"), Some(Typed::Url("https://en.wikipedia.org/wiki/Rust".into())));
        assert_eq!(interpret("localhost:3000"), Some(Typed::Url("http://localhost:3000".into())));
        assert_eq!(interpret("192.168.1.1"), Some(Typed::Url("http://192.168.1.1".into())));
        assert_eq!(interpret("chrome://version"), Some(Typed::Url("chrome://version".into())));
        assert_eq!(interpret("blob:https://shop.sbb.ch/1234-5678"), Some(Typed::Url("blob:https://shop.sbb.ch/1234-5678".into())));
        assert_eq!(interpret("lointain://settings"), Some(Typed::Url("lointain://settings".into())));
        assert!(is_settings("lointain://settings"));
        assert!(is_settings("lointain://settings/"));
        assert!(is_settings("lointain://settings#shortcuts"));
        assert!(is_settings("lointain://settings?q=glass"));
        assert!(is_internal("lointain://settings"));
        assert!(!is_settings("https://example.com"));
        assert_eq!(interpret("lointain://history"), Some(Typed::Url("lointain://history".into())));
        assert!(is_history("lointain://history"));
        assert!(is_history("lointain://history/"));
        assert!(is_history("lointain://history?q=alps"));
        assert!(is_native("lointain://history"));
        assert!(!is_history("https://example.com"));
        // Settings sections are deep links; anything deeper is not Settings.
        assert!(is_settings("lointain://settings/extensions?id=abc"));
        assert!(!is_settings("lointain://settings/extensions/more"));
        assert!(!is_settings("lointain://settingsx"));
        assert_eq!(settings_target("lointain://settings"), None);
        assert_eq!(settings_target("lointain://Settings/Extensions/?id=abc#x"), Some(("extensions".into(), Some("abc".into()))));
        assert_eq!(settings_target("lointain://settings/general"), Some(("general".into(), None)));
        // Both extension managers' addresses lead to Settings, and neither is a tab of its own.
        assert_eq!(interpret("chrome://extensions"), Some(Typed::Url("chrome://extensions".into())));
        for u in ["chrome://extensions", "chrome://extensions/?id=abc", "lointain://extensions", "LOINTAIN://EXTENSIONS/"] {
            assert!(is_extensions(u), "{u}");
            assert!(!is_native(u), "{u}");
        }
        assert!(!is_extensions("https://example.com/extensions"));
        assert_eq!(interpret("rust lang"), Some(Typed::Search("rust lang".into())));
        assert_eq!(interpret("wik"), Some(Typed::Search("wik".into())));
        assert_eq!(interpret("file.c"), Some(Typed::Search("file.c".into())));
        assert_eq!(interpret("   "), None);
    }

    #[test]
    fn hosts_and_search() {
        assert_eq!(host("https://www.example.com:8080/a?b").as_deref(), Some("example.com"));
        assert_eq!(host("https://WWW.example.com/a").as_deref(), Some("example.com"));
        assert_eq!(host("https://www.com/a").as_deref(), Some("www.com"));
        assert_eq!(display("https://WWW.example.com/"), "example.com");
        assert_eq!(display("https://www.com/"), "www.com");
        assert_eq!(interpret("[hello]"), Some(Typed::Search("[hello]".into())));
        assert_eq!(decode_parent_dir("file://localhost/Users/me/Docs/a.pdf"), Some("Docs".into()));
        assert_eq!(decode_parent_dir("file://localhost/a.pdf"), None);
        assert_eq!(search_url("https://duckduckgo.com/?q={}", "a b&c"), "https://duckduckgo.com/?q=a+b%26c");
        assert_eq!(display("https://www.example.com/"), "example.com");
        // Backslash authority confusion, userinfo spoofing, IPv6, non-authority schemes, and bidi overrides.
        assert_eq!(host_str("https://evil.com\\@apple.com/login"), Some("evil.com"));
        assert_eq!(host_str("http://[::1]:8080/x"), Some("[::1]"));
        assert!(!is_sign_in_page("https://evil.com\\@accounts.google.com/"));
        // Lookalikes: the real host is the whole name, not the familiar one it starts with.
        for (url, real) in [
            ("https://chromewebstore.google.com.evil.example/", "chromewebstore.google.com.evil.example"),
            ("https://chromewebstore.google.com@evil.example/", "evil.example"),
            ("https://accounts.google.com.evil.example/login", "accounts.google.com.evil.example"),
        ] {
            assert_eq!(host_str(url), Some(real), "{url}");
        }
        assert_eq!(display("https://apple.com@evil.com/login"), "evil.com/login");
        assert_eq!(display("mailto:alice@example.com"), "mailto:alice@example.com");
        assert_eq!(display("javascript:alert('a@b')"), "javascript:alert('a@b')");
        assert_eq!(display("https://\u{202E}evil.com/\u{2066}path\u{2069}"), "evil.com/path");
        // ZWNJ (Persian) and ZWJ (emoji sequences) in paths must be preserved intact.
        assert_eq!(display("https://example.com/\u{200C}persian/👨\u{200D}👩\u{200D}👧"), "example.com/\u{200C}persian/👨\u{200D}👩\u{200D}👧");
    }

    #[test]
    fn ipv6_international_hosts_and_file_names() {
        assert_eq!(interpret("[::1]:8080"), Some(Typed::Url("http://[::1]:8080".into())));
        assert_eq!(interpret("münchen.de"), Some(Typed::Url("https://münchen.de".into())));
        assert_eq!(interpret("node.js"), Some(Typed::Search("node.js".into())));
        assert_eq!(interpret("report.pdf"), Some(Typed::Search("report.pdf".into())));
        assert_eq!(interpret("nodejs.org"), Some(Typed::Url("https://nodejs.org".into())));
        assert_eq!(interpret("example.rs"), Some(Typed::Url("https://example.rs".into())));
    }

    #[test]
    fn pdf_detection_and_local_paths() {
        assert!(is_pdf_url("https://example.com/docs/report.pdf"));
        assert!(is_pdf_url("https://example.com/docs/REPORT.PDF?dl=1#page=3"));
        assert!(is_pdf_url("file:///Users/me/Quarterly%20Report.pdf"));
        assert!(!is_pdf_url("https://example.com/pdf"));
        assert!(!is_pdf_url("https://example.com/report.pdf.html"));
        assert!(!is_pdf_url("https://pdf.com/"));
        assert!(!is_pdf_path(".pdf"));
        assert!(is_pdf_path("/tmp/invoice.pdf"));

        assert_eq!(
            file_url_from_path("/Users/me/My Report #1 (2026).pdf"),
            Some("file:///Users/me/My%20Report%20%231%20%282026%29.pdf".into())
        );
        assert_eq!(
            file_url_from_path("/tmp/My%20Doc.pdf"),
            Some("file:///tmp/My%20Doc.pdf".into())
        );
        assert_eq!(
            file_path_from_url("file:///Users/me/My%20Report%20%231%20%282026%29.pdf"),
            Some("/Users/me/My Report #1 (2026).pdf".into())
        );
        assert_eq!(
            file_path_from_url("file://localhost/tmp/sample.pdf?x=1#page=2"),
            Some("/tmp/sample.pdf".into())
        );
        assert_eq!(file_path_from_url("https://example.com/sample.pdf"), None);
        assert_eq!(decode_parent_dir("file:///Users/me/Documents/Quarterly%20Report.pdf"), Some("Documents".into()));
        assert_eq!(decode_parent_dir("https://example.com/docs/a.pdf"), None);
        assert_eq!(file_url_from_path("relative/path.pdf"), None);
        // A decomposed accent, `#` and `?` in a name come back whole, never raw in the address.
        let odd = "/tmp/cafe\u{0301} #1?v=2.pdf";
        let encoded = file_url_from_path(odd).unwrap();
        assert!(encoded.starts_with("file:///tmp/") && !encoded.contains(['#', '?']), "{encoded}");
        assert_eq!(file_path_from_url(&encoded).as_deref(), Some(odd));
        // Control characters are refused both ways.
        assert_eq!(file_url_from_path("/tmp/bad\0name.txt"), None);
        assert_eq!(file_url_from_path("/tmp/bad\nname.txt"), None);
        assert_eq!(file_path_from_url("file:///tmp/bad%00name.txt"), None);
        assert_eq!(decode_file_name("file:///Users/me/My%20Report%20%231.pdf"), Some("My Report #1.pdf".into()));
        assert_eq!(decode_file_name("https://example.com/docs/invoice%202026.pdf?x=1"), Some("invoice 2026.pdf".into()));

        assert_eq!(
            interpret_with_home("/tmp/sample.pdf", Some("/Users/me")),
            Some(Typed::Url("file:///tmp/sample.pdf".into()))
        );
        assert_eq!(
            interpret_with_home("~/Downloads/Quarterly Report.pdf", Some("/Users/me")),
            Some(Typed::Url("file:///Users/me/Downloads/Quarterly%20Report.pdf".into()))
        );
        assert_eq!(
            interpret_with_home("/ search words without extension", Some("/Users/me")),
            Some(Typed::Search("/ search words without extension".into()))
        );
        assert_eq!(
            interpret_with_home("/help", Some("/Users/me")),
            Some(Typed::Search("/help".into()))
        );
        assert_eq!(
            interpret_with_home("/r/rust", Some("/Users/me")),
            Some(Typed::Search("/r/rust".into()))
        );
        assert_eq!(
            interpret_with_home("/what is node.js", Some("/Users/me")),
            Some(Typed::Search("/what is node.js".into()))
        );
        assert_eq!(
            interpret_with_home("~/Downloads/report.pdf", None),
            Some(Typed::Search("~/Downloads/report.pdf".into()))
        );
        assert_eq!(
            interpret_with_home("/Users/me/My Folder/notes", Some("/Users/me")),
            Some(Typed::Url("file:///Users/me/My%20Folder/notes".into()))
        );
        assert_eq!(
            interpret_with_home("~/Documents/My Folder", Some("/Users/me")),
            Some(Typed::Url("file:///Users/me/Documents/My%20Folder".into()))
        );
        assert_eq!(with_pdf_navpanes_hidden("https://example.com/report.pdf"), "https://example.com/report.pdf#navpanes=0");
        assert_eq!(with_pdf_navpanes_hidden("https://example.com/report.pdf#page=3"), "https://example.com/report.pdf#page=3");
        assert_eq!(with_pdf_navpanes_hidden("file:///tmp/My%20Doc.pdf"), "file:///tmp/My%20Doc.pdf#navpanes=0");
        assert_eq!(with_pdf_navpanes_hidden("https://example.com/index.html"), "https://example.com/index.html");
        assert_eq!(strip_pdf_navpanes("https://example.com/report.pdf#navpanes=0"), "https://example.com/report.pdf");
        assert_eq!(strip_pdf_navpanes("https://example.com/report.pdf#page=3"), "https://example.com/report.pdf#page=3");
        assert_eq!(strip_pdf_navpanes("https://example.com/index.html#navpanes=0"), "https://example.com/index.html#navpanes=0");
    }
}
