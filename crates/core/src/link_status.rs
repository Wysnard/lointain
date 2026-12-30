//! Pure URL parsing and formatting for the subtle page-corner hovered link status pill.
//!
//! Splits a raw Chromium hovered target URL into an emphasized primary part (`host`, e.g.
//! `www.valgardena.it` or `mailto:alice@example.com`) and a muted secondary part (`rest`, e.g.
//! `/en/hiking/seceda-ridge-trail/?ref=map#top`), while enforcing security and readability rules:
//! - Strips embedded credentials (`user:pass@`) from authority so credentials are never displayed
//!   and `https://bank.com@evil.com` always emphasizes the real host (`evil.com`).
//! - Follows WHATWG authority boundaries (`/`, `\`, `?`, `#`) so backslash tricks like
//!   `https://evil.com\@bank.com` never misrepresent the host.
//! - Strips ASCII control characters and Unicode bidi override/isolate characters so right-to-left
//!   overrides cannot visually invert the host.
//! - Preserves meaningful information: non-default ports, `http://` on insecure HTTP links,
//!   path/query/fragment, and clear formatting for non-web schemes (`mailto:`, `tel:`, `file://`,
//!   `blob:`, `data:`, `javascript:`, `lointain://`, `about:`, custom app schemes).
//! - Caps output length defensively so giant `data:` or tracking URLs never bloat UI layout.

/// Maximum character count preserved in the formatted `host` + `rest` parts combined.
pub const MAX_DISPLAY_CHARS: usize = 320;
/// Maximum character count preserved in the `host` segment before truncation.
const MAX_HOST_CHARS: usize = 160;

/// Formatted hovered link destination split into emphasized (`host`) and muted (`rest`) runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormattedLink {
    /// Emphasized leading segment (real host with optional `http://` or non-default port, or
    /// scheme/address for non-web destinations). Never empty.
    pub host: String,
    /// Muted trailing segment (path, query, fragment, or opaque payload). May be empty.
    pub rest: String,
}

impl FormattedLink {
    /// Plain concatenated text (for accessibility / tests).
    pub fn full_text(&self) -> String {
        let mut s = String::with_capacity(self.host.len() + self.rest.len());
        s.push_str(&self.host);
        s.push_str(&self.rest);
        s
    }
}

/// Parses and formats a raw hovered link target into emphasized (`host`) and muted (`rest`) runs.
/// Returns `None` for empty/whitespace-only inputs.
pub fn format_link_url(raw: &str) -> Option<FormattedLink> {
    let cleaned = sanitize_input(raw);
    if cleaned.is_empty() {
        return None;
    }

    // Separate scheme if present (RFC 3986: ALPHA *( ALPHA / DIGIT / "+" / "-" / "." ) ":").
    let Some((scheme_raw, after_colon)) = split_scheme(&cleaned) else {
        // Fallback for schemeless strings: show sanitized text without inventing a host.
        return Some(cap_parts(truncate_chars(&cleaned, MAX_HOST_CHARS), String::new()));
    };
    let scheme = scheme_raw.to_ascii_lowercase();

    match scheme.as_str() {
        "https" | "http" | "ws" | "wss" | "ftp" => format_hierarchical_web(&scheme, after_colon),
        "file" => format_file(after_colon),
        "mailto" => format_mailto(after_colon),
        "tel" => format_tel(after_colon),
        "data" => format_data(after_colon),
        "blob" => format_blob(after_colon),
        "javascript" => format_opaque("javascript:", after_colon),
        "about" => format_about(after_colon),
        _ => format_other_scheme(&scheme, after_colon),
    }
}

/// Formats `http`, `https`, `ws`, `wss`, and `ftp` URLs using WHATWG authority boundaries.
fn format_hierarchical_web(scheme: &str, after_colon: &str) -> Option<FormattedLink> {
    // Strip exactly the two authority slashes (`//`, `\\`, `/\`, `\/`) so a third slash
    // (`https:///path`) never promotes a path segment into a fake host.
    let bytes = after_colon.as_bytes();
    let rest = if bytes.len() >= 2 && matches!(bytes[0], b'/' | b'\\') && matches!(bytes[1], b'/' | b'\\') {
        &after_colon[2..]
    } else {
        after_colon
    };
    if rest.is_empty() {
        return None;
    }

    // Authority ends at the first `/`, `\`, `?`, or `#`.
    let auth_end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let tail = &rest[auth_end..];

    // Strip userinfo (everything up to and including the LAST `@` in authority).
    let host_port = authority.rsplit_once('@').map(|(_, hp)| hp).unwrap_or(authority);
    let (host_raw, port_raw) = split_host_port(host_port);
    if host_raw.is_empty() {
        return None;
    }

    let host_norm = normalize_host(host_raw);
    if host_norm.is_empty() {
        return None;
    }

    let default_port = match scheme {
        "http" | "ws" => Some("80"),
        "https" | "wss" => Some("443"),
        "ftp" => Some("21"),
        _ => None,
    };
    let port_suffix = match port_raw {
        Some(p) if !p.is_empty() && Some(p) != default_port && p.bytes().all(|b| b.is_ascii_digit()) => {
            format!(":{p}")
        }
        _ => String::new(),
    };

    // Omit `https://` for clean default web links; preserve `http://`, `ws://`, `wss://`, `ftp://`
    // so non-HTTPS transport is never hidden.
    let prefix = if scheme == "https" {
        String::new()
    } else {
        format!("{scheme}://")
    };
    let host = format!("{prefix}{host_norm}{port_suffix}");

    // Normalize leading backslashes in path to `/` for clean display, and omit bare `/`.
    let tail_clean = normalize_web_tail(tail);
    Some(cap_parts(host, tail_clean))
}

fn format_file(after_colon: &str) -> Option<FormattedLink> {
    let rest = after_colon.strip_prefix("//").unwrap_or(after_colon);
    // Strip optional `localhost` or authority host before the path, and strip any userinfo.
    let (host_part, path_part) = if let Some(idx) = rest.find('/') {
        let auth = &rest[..idx];
        let hp = auth.rsplit_once('@').map(|(_, h)| h).unwrap_or(auth);
        (hp, &rest[idx..])
    } else {
        ("", rest)
    };
    let host = if host_part.is_empty() || host_part.eq_ignore_ascii_case("localhost") {
        "file://".to_string()
    } else {
        format!("file://{}", normalize_host(host_part))
    };
    let decoded = decode_safe_utf8(path_part);
    Some(cap_parts(host, decoded))
}

fn format_mailto(after_colon: &str) -> Option<FormattedLink> {
    let (addr, tail) = match after_colon.find(['?', '#']) {
        Some(i) => (&after_colon[..i], &after_colon[i..]),
        None => (after_colon, ""),
    };
    let addr = decode_safe_utf8(addr.trim());
    let host = if addr.is_empty() {
        "mailto:".to_string()
    } else {
        format!("mailto:{addr}")
    };
    Some(cap_parts(host, decode_safe_utf8(tail)))
}

fn format_tel(after_colon: &str) -> Option<FormattedLink> {
    let num = decode_safe_utf8(after_colon.trim());
    let host = if num.is_empty() {
        "tel:".to_string()
    } else {
        format!("tel:{num}")
    };
    Some(cap_parts(host, String::new()))
}

fn format_data(after_colon: &str) -> Option<FormattedLink> {
    // `data:[<mediatype>][;base64],<data>` — emphasize `data:<mediatype>`, mute summary.
    let (meta, payload) = match after_colon.split_once(',') {
        Some((m, p)) => (m, Some(p)),
        None => (after_colon, None),
    };
    let media = meta.split(';').next().unwrap_or("").trim();
    let host = if media.is_empty() {
        "data:".to_string()
    } else {
        format!("data:{media}")
    };
    let rest = match payload {
        Some(_) if meta.contains(';') => {
            let semi = meta.find(';').unwrap_or(meta.len());
            let params = &meta[semi..];
            format!("{params},…")
        }
        Some(p) if !p.is_empty() => {
            let preview = truncate_chars(&decode_safe_utf8(p), 48);
            format!(",{preview}")
        }
        _ => String::new(),
    };
    Some(cap_parts(host, rest))
}

fn format_blob(after_colon: &str) -> Option<FormattedLink> {
    // `blob:https://example.com/uuid` -> emphasize `blob:example.com`, mute `/uuid`.
    if let Some((inner_scheme, inner_after)) = split_scheme(after_colon) {
        let lower = inner_scheme.to_ascii_lowercase();
        if matches!(lower.as_str(), "https" | "http")
            && let Some(inner) = format_hierarchical_web(&lower, inner_after)
        {
            return Some(cap_parts(format!("blob:{}", inner.host), inner.rest));
        }
    }
    Some(cap_parts("blob:".to_string(), after_colon.to_string()))
}

fn format_about(after_colon: &str) -> Option<FormattedLink> {
    let (page, tail) = match after_colon.find(['?', '#']) {
        Some(i) => (&after_colon[..i], &after_colon[i..]),
        None => (after_colon, ""),
    };
    Some(cap_parts(format!("about:{page}"), tail.to_string()))
}

fn format_opaque(prefix: &str, after_colon: &str) -> Option<FormattedLink> {
    Some(cap_parts(prefix.to_string(), after_colon.trim().to_string()))
}

fn format_other_scheme(scheme: &str, after_colon: &str) -> Option<FormattedLink> {
    if let Some(rest) = after_colon.strip_prefix("//") {
        let auth_end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..auth_end];
        let tail = &rest[auth_end..];
        let host_port = authority.rsplit_once('@').map(|(_, hp)| hp).unwrap_or(authority);
        let (host_raw, port_raw) = split_host_port(host_port);
        let host_norm = normalize_host(host_raw);
        let port = match port_raw {
            Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => format!(":{p}"),
            _ => String::new(),
        };
        let host = if host_norm.is_empty() {
            format!("{scheme}://")
        } else {
            format!("{scheme}://{host_norm}{port}")
        };
        let tail_clean = if tail == "/" { String::new() } else { decode_safe_utf8(tail) };
        Some(cap_parts(host, tail_clean))
    } else {
        Some(cap_parts(format!("{scheme}:"), decode_safe_utf8(after_colon)))
    }
}

/// Splits `scheme:rest` if `s` starts with a valid RFC 3986 scheme.
fn split_scheme(s: &str) -> Option<(&str, &str)> {
    let colon = s.find(':')?;
    if colon == 0 {
        return None;
    }
    let scheme = &s[..colon];
    let mut bytes = scheme.bytes();
    let first = bytes.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')) {
        return None;
    }
    Some((scheme, &s[colon + 1..]))
}

/// Splits `host[:port]`, respecting bracketed IPv6 literals like `[::1]:8080`.
fn split_host_port(hp: &str) -> (&str, Option<&str>) {
    if hp.starts_with('[') {
        if let Some(close) = hp.find(']') {
            let host = &hp[..=close];
            let rem = &hp[close + 1..];
            if let Some(port) = rem.strip_prefix(':') {
                return (host, Some(port));
            }
            return (host, None);
        }
        return (hp, None);
    }
    match hp.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h, Some(p)),
        _ => (hp, None),
    }
}

/// Lowercases ASCII letters in a host without mangling non-ASCII labels.
fn normalize_host(host: &str) -> String {
    host.trim()
        .chars()
        .map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c })
        .collect()
}

/// Normalizes web path/query/fragment: omits a bare `/`, converts leading backslashes in path
/// segments to `/`, and decodes safe UTF-8 percent-escapes in the path.
fn normalize_web_tail(tail: &str) -> String {
    if tail.is_empty() || tail == "/" || tail == "\\" {
        return String::new();
    }
    // Split path from query/fragment so we only convert `\` in the path portion.
    let qf_start = tail.find(['?', '#']).unwrap_or(tail.len());
    let path_raw = &tail[..qf_start];
    let qf_raw = &tail[qf_start..];

    let mut path_norm = String::with_capacity(path_raw.len());
    for c in path_raw.chars() {
        if c == '\\' {
            path_norm.push('/');
        } else {
            path_norm.push(c);
        }
    }
    // If path is just `/` and followed by `?` or `#`, keep `/` only if it was present; otherwise
    // keep the query/fragment directly.
    let path_decoded = decode_safe_utf8(&path_norm);
    let qf_decoded = decode_safe_utf8(qf_raw);
    if path_decoded == "/" && qf_decoded.is_empty() {
        return String::new();
    }
    format!("{path_decoded}{qf_decoded}")
}

/// Strips ASCII control chars and Unicode bidirectional override/isolate formatting characters
/// from raw input, and trims surrounding whitespace.
fn sanitize_input(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(trimmed.len().min(MAX_DISPLAY_CHARS * 4));
    for ch in trimmed.chars() {
        if ch.is_control() || is_bidi_control(ch) {
            continue;
        }
        out.push(ch);
        // Hard cap raw scan to prevent pathological multi-megabyte `data:` URLs from doing
        // unnecessary work.
        if out.len() >= 8192 {
            break;
        }
    }
    out
}

fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{061C}'
            | '\u{200E}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Decodes valid UTF-8 `%XX` sequences when they produce safe, printable, non-reserved characters
/// (never decoding control chars, bidi controls, or structural delimiters like `/`, `?`, `#`, `@`, `%`).
fn decode_safe_utf8(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            // Collect consecutive valid `%XX` bytes so multi-byte UTF-8 sequences decode intact.
            let start = i;
            let mut decoded_bytes = Vec::new();
            while i + 2 < bytes.len()
                && bytes[i] == b'%'
                && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
            {
                decoded_bytes.push((hi << 4) | lo);
                i += 3;
            }
            if decoded_bytes.is_empty() {
                out.push('%');
                i += 1;
                continue;
            }
            if let Ok(decoded_str) = std::str::from_utf8(&decoded_bytes)
                && decoded_str.chars().all(is_safe_decoded_char)
            {
                out.push_str(decoded_str);
            } else {
                // Keep original percent-encoding intact for unsafe/invalid sequences.
                out.push_str(&s[start..i]);
            }
            continue;
        }
        // Safe because ASCII/UTF-8 char boundaries are preserved outside `%XX`.
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_safe_decoded_char(c: char) -> bool {
    if c.is_control() || is_bidi_control(c) {
        return false;
    }
    // Keep structural URL delimiters encoded so decoding can never alter perceived URL structure.
    !matches!(c, '/' | '\\' | '?' | '#' | '@' | '%' | '\u{007F}')
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut it = s.chars();
    let prefix: String = it.by_ref().take(max_chars).collect();
    if it.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn cap_parts(host: String, rest: String) -> FormattedLink {
    let host = truncate_chars(&host, MAX_HOST_CHARS);
    let host_chars = host.chars().count();
    let rem = MAX_DISPLAY_CHARS.saturating_sub(host_chars);
    let rest = if rem == 0 { String::new() } else { truncate_chars(&rest, rem) };
    FormattedLink { host, rest }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_standard_https_urls_with_host_and_muted_path() {
        let f = format_link_url("https://www.valgardena.it/en/hiking/seceda-ridge-trail/").unwrap();
        assert_eq!(f.host, "www.valgardena.it");
        assert_eq!(f.rest, "/en/hiking/seceda-ridge-trail/");

        let root = format_link_url("https://example.com/").unwrap();
        assert_eq!(root.host, "example.com");
        assert_eq!(root.rest, "");

        let qf = format_link_url("https://en.wikipedia.org/wiki/Val_Gardena?oldid=42#Geography").unwrap();
        assert_eq!(qf.host, "en.wikipedia.org");
        assert_eq!(qf.rest, "/wiki/Val_Gardena?oldid=42#Geography");
    }

    #[test]
    fn preserves_http_scheme_and_non_default_ports_and_omits_default_ports() {
        let http = format_link_url("http://example.com/login").unwrap();
        assert_eq!(http.host, "http://example.com");
        assert_eq!(http.rest, "/login");

        let default_https = format_link_url("https://example.com:443/docs").unwrap();
        assert_eq!(default_https.host, "example.com");
        assert_eq!(default_https.rest, "/docs");

        let default_http = format_link_url("http://localhost:80/api").unwrap();
        assert_eq!(default_http.host, "http://localhost");
        assert_eq!(default_http.rest, "/api");

        let custom_port = format_link_url("https://localhost:8443/app").unwrap();
        assert_eq!(custom_port.host, "localhost:8443");
        assert_eq!(custom_port.rest, "/app");

        let ipv6 = format_link_url("http://[::1]:3000/status").unwrap();
        assert_eq!(ipv6.host, "http://[::1]:3000");
        assert_eq!(ipv6.rest, "/status");
    }

    #[test]
    fn never_shows_credentials_or_misrepresents_host_on_spoofing_attempts() {
        // Basic auth credentials stripped.
        let creds = format_link_url("https://alice:s3cr3t@example.com/account").unwrap();
        assert_eq!(creds.host, "example.com");
        assert_eq!(creds.rest, "/account");
        assert!(!creds.full_text().contains("alice"));
        assert!(!creds.full_text().contains("s3cr3t"));

        // Phishing `@` trick: real host is after the LAST `@`.
        let phish = format_link_url("https://www.bank.com@evil.example/login").unwrap();
        assert_eq!(phish.host, "evil.example");
        assert_eq!(phish.rest, "/login");

        // Multiple `@` signs in authority.
        let multi_at = format_link_url("https://a@b@real.example/x").unwrap();
        assert_eq!(multi_at.host, "real.example");
        assert_eq!(multi_at.rest, "/x");

        // Backslash authority termination (WHATWG): `evil.com` is the real host, NOT `bank.com`.
        let backslash = format_link_url(r"https://evil.com\@bank.com/login").unwrap();
        assert_eq!(backslash.host, "evil.com");
        assert_eq!(backslash.rest, "/@bank.com/login");

        // Same backslash authority boundary for custom schemes (`format_other_scheme`).
        let other_backslash = format_link_url(r"custom://evil.com\@trusted.com/path").unwrap();
        assert_eq!(other_backslash.host, "custom://evil.com");
        assert_eq!(other_backslash.rest, r"\@trusted.com/path");

        // Leading ASCII and multi-byte Unicode whitespace in `data:` URLs must never panic or slice inside a char.
        let data_ws = format_link_url("data:  text/plain;base64,SGVsbG8=").unwrap();
        assert_eq!(data_ws.host, "data:text/plain");
        assert_eq!(data_ws.rest, ";base64,…");
        let data_uni = format_link_url("data:\u{2003}a;base64,x").unwrap();
        assert_eq!(data_uni.host, "data:a");
        assert_eq!(data_uni.rest, ";base64,…");

        // Bidi RLO/LRO spoofing stripped.
        let bidi = format_link_url("https://example.com/\u{202E}fdp.exe").unwrap();
        assert_eq!(bidi.host, "example.com");
        assert!(!bidi.full_text().contains('\u{202E}'));
        let bidi_host = format_link_url("https://\u{202E}moc.elppa.evil.com/login").unwrap();
        assert!(!bidi_host.full_text().contains('\u{202E}'));
    }

    #[test]
    fn handles_non_web_destinations_cleanly() {
        let mail = format_link_url("mailto:hello@lointain.app?subject=Feedback").unwrap();
        assert_eq!(mail.host, "mailto:hello@lointain.app");
        assert_eq!(mail.rest, "?subject=Feedback");

        let tel = format_link_url("tel:+41441234567").unwrap();
        assert_eq!(tel.host, "tel:+41441234567");
        assert_eq!(tel.rest, "");

        let file = format_link_url("file:///Users/me/Q4%20Report.pdf").unwrap();
        assert_eq!(file.host, "file://");
        assert_eq!(file.rest, "/Users/me/Q4 Report.pdf");

        let blob = format_link_url("blob:https://shop.sbb.ch/1234-5678").unwrap();
        assert_eq!(blob.host, "blob:shop.sbb.ch");
        assert_eq!(blob.rest, "/1234-5678");

        let data = format_link_url("data:text/html;base64,SGVsbG8gd29ybGQ=").unwrap();
        assert_eq!(data.host, "data:text/html");
        assert_eq!(data.rest, ";base64,…");

        let js = format_link_url("javascript:void(0)").unwrap();
        assert_eq!(js.host, "javascript:");
        assert_eq!(js.rest, "void(0)");

        let internal = format_link_url("lointain://settings#shortcuts").unwrap();
        assert_eq!(internal.host, "lointain://settings");
        assert_eq!(internal.rest, "#shortcuts");

        let custom = format_link_url("slack://user:secret@open/channel?id=C123").unwrap();
        assert_eq!(custom.host, "slack://open");
        assert_eq!(custom.rest, "/channel?id=C123");
    }

    #[test]
    fn handles_empty_whitespace_and_extreme_lengths() {
        assert_eq!(format_link_url(""), None);
        assert_eq!(format_link_url("   \n\t  "), None);
        assert_eq!(format_link_url("https:///no-host"), None);

        let huge_path = format!("https://example.com/{}", "a".repeat(2000));
        let formatted = format_link_url(&huge_path).unwrap();
        assert_eq!(formatted.host, "example.com");
        assert!(formatted.full_text().chars().count() <= MAX_DISPLAY_CHARS + 2);

        let huge_data = format!("data:image/png;base64,{}", "A".repeat(100_000));
        let formatted_data = format_link_url(&huge_data).unwrap();
        assert_eq!(formatted_data.host, "data:image/png");
        assert_eq!(formatted_data.rest, ";base64,…");
    }

    #[test]
    fn decodes_safe_utf8_in_paths_without_breaking_delimiters() {
        let wiki = format_link_url("https://de.wikipedia.org/wiki/Z%C3%BCrich").unwrap();
        assert_eq!(wiki.host, "de.wikipedia.org");
        assert_eq!(wiki.rest, "/wiki/Zürich");

        // Structural `%2F` stays encoded so path structure is never misrepresented.
        let slash = format_link_url("https://example.com/a%2Fb").unwrap();
        assert_eq!(slash.rest, "/a%2Fb");
    }
}
