//! What the user typed: a URL to open or words to search.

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
    for scheme in ["http://", "https://", "chrome://", "file://", "chrome-extension://", "view-source:"] {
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
    let host = lower.split(['/', '?', '#']).next().unwrap_or("");
    let host_no_port = host.split(':').next().unwrap_or("");
    if host_no_port == "localhost" || is_ipv4(host_no_port) {
        return Some(Typed::Url(format!("http://{s}")));
    }
    if let Some((name, tld)) = host_no_port.rsplit_once('.')
        && !name.is_empty()
        && tld.len() >= 2
        && tld.chars().all(|c| c.is_ascii_alphabetic())
        && host_no_port.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return Some(Typed::Url(format!("https://{s}")));
    }
    Some(Typed::Search(s.into()))
}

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
}
