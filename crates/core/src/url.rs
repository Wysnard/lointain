//! What the user typed: a URL to open or words to search.

/// Lointain's built-in native Settings tab URL.
pub const SETTINGS_URL: &str = "lointain://settings";

/// True when `url` names Lointain's native Settings tab (`lointain://settings` with optional `/`, `?…`, or `#…`).
pub fn is_settings(url: &str) -> bool {
    let t = url.trim();
    let base = t.split(['?', '#']).next().unwrap_or(t).trim_end_matches('/');
    base.eq_ignore_ascii_case(SETTINGS_URL)
}

/// True when `url` uses Lointain's internal `lointain://` scheme.
pub fn is_internal(url: &str) -> bool {
    url.trim().to_ascii_lowercase().starts_with("lointain://")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    Url(String),
    Search(String),
}

/// Reads typed input the way an address bar does.
/// - Has a scheme (`https://`, `chrome://`, `file://`, `about:`) → as is.
/// - `localhost`, an IPv4 address or `host.tld` with no spaces → `https://` added
///   (`http://` for localhost and IPs).
/// - Anything else → a search.
pub fn interpret(input: &str) -> Option<Typed> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    for scheme in ["http://", "https://", "chrome://", "lointain://", "file://", "chrome-extension://", "view-source:"] {
        if lower.starts_with(scheme) {
            return Some(Typed::Url(s.into()));
        }
    }
    if lower == "about:blank" || lower.starts_with("about:") {
        return Some(Typed::Url(s.into()));
    }
    if s.contains(char::is_whitespace) {
        return Some(Typed::Search(s.into()));
    }
    let lower_full = s.to_lowercase();
    let host = lower_full.split(['/', '?', '#']).next().unwrap_or("");
    // A bracketed IPv6 address, with or without a port: [::1]:8080.
    if host.starts_with('[') && host.contains(']') {
        return Some(Typed::Url(format!("http://{s}")));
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

/// File endings that are not top-level domains ("node.js"). Country domains that double as
/// endings (.rs, .py, .md) stay addresses.
const FILE_ENDINGS: [&str; 7] = ["js", "ts", "json", "txt", "toml", "html", "css"];

fn is_ipv4(s: &str) -> bool {
    let parts: Vec<_> = s.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.len() <= 3 && p.parse::<u8>().is_ok())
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
    let rest = url.split_once("://").map(|(_, r)| r)?;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?.split(':').next()?;
    if host.is_empty() {
        return None;
    }
    Some(host.trim_start_matches("www.").to_string())
}

/// A short form for display: host plus path, no scheme, no trailing slash.
pub fn display(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    rest.trim_start_matches("www.").trim_end_matches('/').to_string()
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
        assert_eq!(interpret("lointain://settings"), Some(Typed::Url("lointain://settings".into())));
        assert!(is_settings("lointain://settings"));
        assert!(is_settings("lointain://settings/"));
        assert!(is_settings("lointain://settings#shortcuts"));
        assert!(is_settings("lointain://settings?q=glass"));
        assert!(is_internal("lointain://settings"));
        assert!(!is_settings("https://example.com"));
        assert_eq!(interpret("rust lang"), Some(Typed::Search("rust lang".into())));
        assert_eq!(interpret("wik"), Some(Typed::Search("wik".into())));
        assert_eq!(interpret("file.c"), Some(Typed::Search("file.c".into())));
        assert_eq!(interpret("   "), None);
    }

    #[test]
    fn hosts_and_search() {
        assert_eq!(host("https://www.example.com:8080/a?b").as_deref(), Some("example.com"));
        assert_eq!(search_url("https://duckduckgo.com/?q={}", "a b&c"), "https://duckduckgo.com/?q=a+b%26c");
        assert_eq!(display("https://www.example.com/"), "example.com");
    }

    #[test]
    fn ipv6_international_hosts_and_file_names() {
        assert_eq!(interpret("[::1]:8080"), Some(Typed::Url("http://[::1]:8080".into())));
        assert_eq!(interpret("münchen.de"), Some(Typed::Url("https://münchen.de".into())));
        assert_eq!(interpret("node.js"), Some(Typed::Search("node.js".into())));
        assert_eq!(interpret("nodejs.org"), Some(Typed::Url("https://nodejs.org".into())));
        assert_eq!(interpret("example.rs"), Some(Typed::Url("https://example.rs".into())));
    }
}
