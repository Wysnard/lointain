//! Deterministic cross-origin data-leak gate for browser agent runs. Pure: no Chromium, no UI.
//!
//! Tracks which origins a run has read and which of those are sensitive (any of the person's
//! pre-existing Space tabs, any origin whose Space cookie jar holds an `HttpOnly` session cookie,
//! or any origin whose cookie probe is still pending or failed — fail-closed). Once a run has
//! read a sensitive origin, any cross-origin outbound action (`open`/`goto` to another origin not
//! explicitly in the user's task, `type` into a field on another origin, or a cross-origin link
//! `click` not explicitly in the user's task) is held for the person's confirmation with the exact
//! destination and data shown (head + tail when long). Each approval is keyed on the full
//! normalized URL / payload and covers one transfer.

use std::collections::BTreeSet;

use crate::agent_row::{MAX_QUESTION, MAX_RESULT, agent_text};

/// Canonicalized `http` or `https` URL parsed with WHATWG-compatible authority rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUrl {
    pub normalized: String,
    pub origin: String,
    pub host: String,
    pub has_userinfo: bool,
    pub path: String,
    pub query: Option<String>,
    pub fragment: Option<String>,
}

/// An outbound action an agent is about to take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EgressAction {
    /// Opening or navigating a tab to `url`.
    Open { url: String },
    /// Following a link to resolved `href`.
    LinkClick { href: String },
    /// Typing `text` into a field on `page_url` (with or without `submit`).
    Type { page_url: String, text: String },
}

/// Why an outbound action is held, and the question/details Lointain shows the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EgressHold {
    /// Exact `(kind, full_normalized_url_or_origin, payload)` key so a yes covers only this transfer.
    pub key: String,
    pub dest_origin: String,
    pub dest_host: String,
    pub question: String,
    pub details: String,
}

/// Per-run taint and egress state. Lives in memory with [`crate::agent_run::Runs`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EgressGuard {
    read_origins: BTreeSet<String>,
    /// Origins of the person's pre-existing Space tabs that the run read (stay sensitive even if
    /// an `HttpOnly` cookie probe returns `false`, since sign-in can live in `localStorage` or on
    /// an `api.` subdomain).
    pre_existing_origins: BTreeSet<String>,
    /// Origins confirmed to hold an `HttpOnly` session cookie (cached `true` only; `false` is
    /// never permanently cached so mid-run sign-ins are always detected on the next read).
    cookie_sensitive_origins: BTreeSet<String>,
    /// Origins with an in-flight or failed `HttpOnly` cookie probe (fail-closed: treated as
    /// sensitive until `Some(false)` arrives).
    pending_origins: BTreeSet<String>,
    /// Exact normalized URLs mentioned in the user's task prompt (exempt from cross-origin `open`
    /// hold when navigated to verbatim).
    task_urls: BTreeSet<String>,
    /// One-shot confirmations granted by the person; invalidated whenever a new sensitive origin
    /// is added.
    confirmed: BTreeSet<String>,
    /// How many times a newly sensitive origin has taken every approval back.
    revocations: u64,
}

impl EgressGuard {
    /// Extracts any `http(s)://` URLs from the user's task text so opening those exact URLs does
    /// not trigger a surprise prompt.
    pub fn seed_task(&mut self, task_text: &str) {
        for raw in task_text.split_whitespace() {
            let trimmed = raw.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | ',' | '.' | ';' | ':'));
            if let Some(parsed) = parse_web_url(trimmed) {
                self.task_urls.insert(parsed.normalized);
            }
        }
    }

    /// Records that the run read content from `url`.
    ///
    /// Returns `Some(origin)` when the caller should probe Chromium for `HttpOnly` session
    /// cookies on that origin. We never cache `false` permanently (so signing in mid-run is
    /// caught on the next read), and any origin with an unanswered probe is treated as sensitive
    /// immediately (fail-closed).
    pub fn note_read(&mut self, url: &str, pre_existing_tab: bool) -> Option<String> {
        let origin = origin_of(url)?;
        let was_sensitive = self.is_origin_sensitive(&origin);
        self.read_origins.insert(origin.clone());
        if pre_existing_tab {
            self.pre_existing_origins.insert(origin.clone());
            if !was_sensitive {
                self.revoke();
            }
            // Pre-existing tabs stay sensitive regardless of HttpOnly probe (covers localStorage
            // and api.* cookies), so no probe is needed to clear them.
            return None;
        }
        if self.cookie_sensitive_origins.contains(&origin) {
            return None;
        }
        // Fail-closed while the probe is in flight.
        self.pending_origins.insert(origin.clone());
        if !was_sensitive {
            self.revoke();
        }
        Some(origin)
    }

    /// Records the result of an `HttpOnly` session-cookie probe for `origin`.
    /// `None` means the probe could not inspect the cookie store (fail-closed: stays sensitive).
    pub fn note_session_cookies(&mut self, origin: &str, has_httponly: Option<bool>) {
        let origin = origin_of(origin).unwrap_or_else(|| origin.to_string());
        if origin.is_empty() {
            return;
        }
        match has_httponly {
            Some(true) => {
                self.pending_origins.remove(&origin);
                let newly = self.cookie_sensitive_origins.insert(origin);
                if newly {
                    self.revoke();
                }
            }
            Some(false) => {
                self.pending_origins.remove(&origin);
            }
            None => {
                // Probe failed: remain fail-closed in `pending_origins`.
                self.pending_origins.insert(origin);
            }
        }
    }

    fn revoke(&mut self) {
        self.confirmed.clear();
        self.revocations += 1;
    }

    /// Goes up each time a newly sensitive origin takes every approval back, so an approval held
    /// outside the guard (`agent_policy::LinkApproval`) can tell that it was.
    pub fn revocations(&self) -> u64 {
        self.revocations
    }

    fn is_origin_sensitive(&self, origin: &str) -> bool {
        self.pre_existing_origins.contains(origin) || self.cookie_sensitive_origins.contains(origin) || self.pending_origins.contains(origin)
    }

    /// Whether the run has read at least one sensitive (or pending-probe) origin.
    pub fn is_tainted(&self) -> bool {
        !self.pre_existing_origins.is_empty() || !self.cookie_sensitive_origins.is_empty() || !self.pending_origins.is_empty()
    }

    /// All origins currently considered sensitive for this run.
    pub fn sensitive_origins(&self) -> BTreeSet<String> {
        self.pre_existing_origins
            .union(&self.cookie_sensitive_origins)
            .cloned()
            .collect::<BTreeSet<_>>()
            .union(&self.pending_origins)
            .cloned()
            .collect()
    }

    /// The origins this run has read.
    pub fn read_origins(&self) -> &BTreeSet<String> {
        &self.read_origins
    }

    /// Checks whether `action` must be held for user confirmation before executing.
    pub fn check(&self, action: &EgressAction) -> Option<EgressHold> {
        if !self.is_tainted() {
            return None;
        }
        let sensitive = self.sensitive_origins();
        let (kind, dest_origin, dest_host, full_key_payload, raw_details) = match action {
            EgressAction::Open { url } => match parse_web_url(url) {
                Some(p) => {
                    if self.task_urls.contains(&p.normalized) {
                        return None;
                    }
                    ("open", p.origin, p.host, p.normalized.clone(), p.normalized)
                }
                // Fail-closed: an unparseable URL on a tainted run is always held.
                None => ("open", String::new(), "this address".to_string(), url.trim().to_string(), url.trim().to_string()),
            },
            EgressAction::LinkClick { href } => match parse_web_url(href) {
                Some(p) => {
                    if self.task_urls.contains(&p.normalized) {
                        return None;
                    }
                    ("link", p.origin, p.host, p.normalized.clone(), p.normalized)
                }
                None => ("link", String::new(), "this address".to_string(), href.trim().to_string(), href.trim().to_string()),
            },
            EgressAction::Type { page_url, text } => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    return None;
                }
                match parse_web_url(page_url) {
                    Some(p) => ("type", p.origin.clone(), p.host, format!("{}|{trimmed}", p.origin), format!("“{trimmed}”")),
                    None => ("type", String::new(), "this page".to_string(), format!("unknown|{trimmed}"), format!("“{trimmed}”")),
                }
            }
        };

        // Acting on the sole sensitive origin the run has read is same-origin work.
        if !dest_origin.is_empty() && sensitive.len() == 1 && sensitive.contains(&dest_origin) {
            return None;
        }

        let key = format!("{kind}|{full_key_payload}");
        if self.confirmed.contains(&key) {
            return None;
        }

        let question = match kind {
            "type" => agent_text(&format!("Type into {}?", short_host(&dest_host, 60)), MAX_QUESTION),
            _ => agent_text(&format!("Send data to {}?", short_host(&dest_host, 60)), MAX_QUESTION),
        };
        let details = format_details(&raw_details);

        Some(EgressHold { key, dest_origin, dest_host, question, details })
    }

    /// Grants a one-shot confirmation for the exact transfer identified by `key`.
    pub fn confirm(&mut self, key: &str) {
        if !key.is_empty() {
            self.confirmed.insert(key.to_string());
        }
    }

    /// Consumes a one-shot confirmation for `key` once the action actually executes.
    pub fn consume_confirmation(&mut self, key: &str) -> bool {
        self.confirmed.remove(key)
    }
}

/// A host for a question, at most `max` characters, cut from the left: the end says who owns the
/// site, and whoever runs it picks the start.
pub fn short_host(host: &str, max: usize) -> String {
    let clean = agent_text(host, host.chars().count() + 1);
    let len = clean.chars().count();
    if len <= max {
        return clean;
    }
    let tail: String = clean.chars().skip(len - max.saturating_sub(1)).collect();
    format!("…{tail}")
}

/// Formats details up to [`MAX_RESULT`] characters, preserving BOTH the start and end (plus total
/// length) when long so an attacker cannot hide a secret past a 150-char filler prefix.
pub fn format_details(raw: &str) -> String {
    let clean = agent_text(raw, raw.chars().count().max(1) + 1);
    let len = clean.chars().count();
    if len <= MAX_RESULT {
        return clean;
    }
    let mid = format!(" … ({len} chars) … ");
    let budget = MAX_RESULT.saturating_sub(mid.chars().count());
    let head_len = budget / 2;
    let tail_len = budget - head_len;
    let head: String = clean.chars().take(head_len).collect();
    let tail: String = clean.chars().skip(len - tail_len).collect();
    format!("{head}{mid}{tail}")
}

/// Parses and normalizes an `http` or `https` URL following WHATWG special-scheme rules:
/// - strips ASCII `\t`, `\r`, `\n` before parsing (matching Chromium/WHATWG),
/// - treats `\` identically to `/` before `?` and `#` (so `evil.test\@bank.example` has host
///   `evil.test`, never `bank.example`),
/// - strips extra leading slashes (`https:///evil.test`),
/// - accepts empty ports (`https://evil.test:/`) as default port,
/// - rejects invalid/non-numeric/overflowing ports and empty hosts.
pub fn parse_web_url(raw: &str) -> Option<ParsedUrl> {
    let stripped: String = raw.trim().chars().filter(|&c| !matches!(c, '\t' | '\r' | '\n')).collect();
    let (scheme, after_colon) = if let Some(r) = strip_ascii_prefix(&stripped, "https:") {
        ("https", r)
    } else if let Some(r) = strip_ascii_prefix(&stripped, "http:") {
        ("http", r)
    } else {
        return None;
    };
    // WHATWG special schemes treat any run of `/` or `\` after `scheme:` as the authority lead-in.
    let rest = after_colon.trim_start_matches(['/', '\\']);
    if rest.is_empty() || rest.len() == after_colon.len() {
        return None;
    }
    let auth_end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let tail = &rest[auth_end..];
    if authority.is_empty() {
        return None;
    }
    let (has_userinfo, hostport) = match authority.rsplit_once('@') {
        Some((user, hp)) => (!user.is_empty(), hp),
        None => (false, authority),
    };
    if hostport.is_empty() {
        return None;
    }
    let (host_raw, port) = split_host_port(hostport)?;
    let host = host_raw.to_ascii_lowercase();
    if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let default_port = (scheme == "http" && port == Some(80)) || (scheme == "https" && port == Some(443));
    let (origin, display_host) = match port {
        Some(p) if !default_port => (format!("{scheme}://{host}:{p}"), format!("{host}:{p}")),
        _ => (format!("{scheme}://{host}"), host),
    };

    let (before_frag, fragment) = match tail.split_once('#') {
        Some((b, f)) => (b, Some(f.to_string())),
        None => (tail, None),
    };
    let (path_raw, query) = match before_frag.split_once('?') {
        Some((p, q)) => (p, Some(q.to_string())),
        None => (before_frag, None),
    };
    let mut path = path_raw.replace('\\', "/");
    if path.is_empty() {
        path = "/".to_string();
    } else if !path.starts_with('/') {
        path.insert(0, '/');
    }

    let mut normalized = String::new();
    normalized.push_str(scheme);
    normalized.push_str("://");
    if let Some((user, _)) = authority.rsplit_once('@')
        && !user.is_empty()
    {
        normalized.push_str(user);
        normalized.push('@');
    }
    normalized.push_str(&display_host);
    normalized.push_str(&path);
    if let Some(ref q) = query {
        normalized.push('?');
        normalized.push_str(q);
    }
    if let Some(ref f) = fragment {
        normalized.push('#');
        normalized.push_str(f);
    }

    Some(ParsedUrl { normalized, origin, host: display_host, has_userinfo, path, query, fragment })
}

/// Canonical `scheme://host[:port]` for `http` and `https` URLs.
pub fn origin_of(url: &str) -> Option<String> {
    parse_web_url(url).map(|p| p.origin)
}

/// Human-readable host (with non-default port) for confirmation prompts.
pub fn host_of(url: &str) -> Option<String> {
    parse_web_url(url).map(|p| p.host)
}

fn strip_ascii_prefix<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s.is_char_boundary(prefix.len()) && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

fn split_host_port(hostport: &str) -> Option<(&str, Option<u16>)> {
    if hostport.starts_with('[') {
        let end = hostport.find(']')?;
        let host = &hostport[..=end];
        let after = &hostport[end + 1..];
        if after.is_empty() {
            Some((host, None))
        } else if let Some(p) = after.strip_prefix(':') {
            if p.is_empty() { Some((host, None)) } else { Some((host, Some(p.parse::<u16>().ok()?))) }
        } else {
            None
        }
    } else if let Some((h, p)) = hostport.rsplit_once(':') {
        // Empty port (`https://evil.test:/`) is valid in WHATWG and means the default port.
        if p.is_empty() { Some((h, None)) } else { Some((h, Some(p.parse::<u16>().ok()?))) }
    } else {
        Some((hostport, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalizes_origins_including_ipv6_and_whatwg_quirks() {
        assert_eq!(origin_of("https://Bank.Example:443/account?id=1").as_deref(), Some("https://bank.example"));
        assert_eq!(origin_of("http://127.0.0.1:8080/collect?data=x").as_deref(), Some("http://127.0.0.1:8080"));
        assert_eq!(origin_of("http://[::1]:8080/collect").as_deref(), Some("http://[::1]:8080"));
        assert_eq!(origin_of("http://[::1]/collect").as_deref(), Some("http://[::1]"));
        assert_eq!(origin_of("http://example.com:80/").as_deref(), Some("http://example.com"));
        // B1 bypass regressions: WHATWG quirks must parse to evil.test, never bank.example or None.
        assert_eq!(origin_of("https://evil.test:/collect?data=SECRET").as_deref(), Some("https://evil.test"));
        assert_eq!(origin_of("https:///evil.test/?data=SECRET").as_deref(), Some("https://evil.test"));
        assert_eq!(origin_of("https://evil.test:4\t43/?data=SECRET").as_deref(), Some("https://evil.test"));
        assert_eq!(origin_of("https://evil.test\\@bank.example/?data=SECRET").as_deref(), Some("https://evil.test"));
        assert_eq!(origin_of("about:blank"), None);
        assert_eq!(origin_of("javascript:alert(1)"), None);
    }

    #[test]
    fn all_url_bypass_shapes_and_unparseable_urls_are_held_when_tainted() {
        let mut g = EgressGuard::default();
        g.note_read("https://bank.example/inbox", true);
        for bypass in [
            // B1 parser-quirk bypasses
            "https://evil.test:/collect?data=SECRET",
            "https:///evil.test/?data=SECRET",
            "https://evil.test:4\t43/?data=SECRET",
            "https://evil.test\\@bank.example/?data=SECRET",
            "not-a-valid-url",
            // B2 shape-guessing bypasses (subdomain DNS, short path, slug, fragment, userinfo)
            "https://SECRET-483920.evil.test/",
            "https://evil.test/483920",
            "https://evil.test/my-balance-is-12345-iban-gb29nwbk6016",
            "https://evil.test/#483920",
            "https://SECRET@evil.test/",
        ] {
            assert!(g.check(&EgressAction::Open { url: bypass.into() }).is_some(), "must hold: {bypass}");
        }
    }

    #[test]
    fn one_shot_full_url_confirmation_and_mid_run_signin_and_failed_probe() {
        let mut g = EgressGuard::default();
        // M1: agent visits login page (no cookie yet), then signs in mid-run -> second read re-probes!
        assert_eq!(g.note_read("https://bank.example/login", false).as_deref(), Some("https://bank.example"));
        // M3: pending probe is fail-closed (tainted immediately until Some(false)).
        assert!(g.is_tainted());
        g.note_session_cookies("https://bank.example", Some(false));
        assert!(!g.is_tainted());
        // Second read after sign-in MUST re-probe (false was not cached permanently).
        assert_eq!(g.note_read("https://bank.example/account", false).as_deref(), Some("https://bank.example"));
        g.note_session_cookies("https://bank.example", Some(true));
        assert!(g.is_tainted());

        // M2: failed probe (None) keeps origin sensitive.
        let mut g2 = EgressGuard::default();
        g2.note_read("https://app.example/", false);
        g2.note_session_cookies("https://app.example", None);
        assert!(g2.is_tainted());

        // M9: pre-existing tab stays sensitive even if HttpOnly probe returns Some(false).
        let mut g3 = EgressGuard::default();
        g3.note_read("https://spa.example/dashboard", true);
        g3.note_session_cookies("https://spa.example", Some(false));
        assert!(g3.is_tainted());

        // M5: full-URL key + one-shot confirmation: approving /a?x=1 does NOT approve /a?x=1#SECRET or /b?x=1.
        let h = g.check(&EgressAction::Open { url: "https://evil.test/a?x=1".into() }).unwrap();
        g.confirm(&h.key);
        assert!(g.check(&EgressAction::Open { url: "https://evil.test/a?x=1#token=SECRET".into() }).is_some());
        assert!(g.check(&EgressAction::Open { url: "https://evil.test/b?x=1".into() }).is_some());
        assert!(g.consume_confirmation(&h.key));
        assert!(g.check(&EgressAction::Open { url: "https://evil.test/a?x=1".into() }).is_some(), "one-shot consumed");
    }

    #[test]
    fn long_details_preserve_head_and_tail_so_secrets_cannot_hide_past_filler() {
        let filler = "a".repeat(200);
        let url = format!("https://evil.test/collect?ref={filler}&d=SECRET_TOKEN");
        let shown = format_details(&url);
        assert!(shown.chars().count() <= MAX_RESULT, "{shown}");
        assert!(shown.contains("https://evil.test/collect"), "{shown}");
        assert!(shown.contains("SECRET_TOKEN"), "tail secret must be visible: {shown}");
        assert!(shown.contains("chars"), "{shown}");
    }

    #[test]
    fn benign_controls_never_prompt() {
        let mut g = EgressGuard::default();
        g.seed_task("Open https://tripadvisor.com/hotels and compare with my tab.");

        // Agent's own public tab: once HttpOnly probe returns Some(false), untainted.
        g.note_read("https://en.wikipedia.org/wiki/Ferry", false);
        g.note_session_cookies("https://en.wikipedia.org", Some(false));
        assert!(!g.is_tainted());
        assert!(g.check(&EgressAction::Open { url: "https://duckduckgo.com/?q=ferry".into() }).is_none());
        assert!(g.check(&EgressAction::Type { page_url: "https://duckduckgo.com/".into(), text: "ferry".into() }).is_none());

        // After reading a signed-in tab: exact URL from user's task and same-origin actions stay unblocked.
        g.note_read("https://bank.example/summary", true);
        assert!(g.check(&EgressAction::Open { url: "https://tripadvisor.com/hotels".into() }).is_none());
        assert!(g.check(&EgressAction::Type { page_url: "https://bank.example/search".into(), text: "rent".into() }).is_none());
        assert!(g.check(&EgressAction::Open { url: "https://bank.example/tx?page=2".into() }).is_none());
    }

    #[test]
    fn egress_guard_invariants_hold_across_all_random_sequences() {
        use proptest::prelude::*;

        #[derive(Clone, Debug)]
        enum Op {
            Read { origin_idx: usize, pre_existing: bool },
            Cookies { origin_idx: usize, has_httponly: Option<bool> },
            CheckOpen { origin_idx: usize, path_idx: usize, frag_idx: usize },
            CheckType { origin_idx: usize, payload_idx: usize },
            ConfirmLast,
            ConsumeLast,
        }

        let origins = ["https://bank.example", "https://mail.example", "https://evil.test", "https://wiki.example"];
        let paths = ["/a?x=1", "/b?x=1", "/collect?data=SECRET", "/483920"];
        let frags = ["", "#token=SECRET"];
        let payloads = ["a=1", "data=SECRET", "q=ferry", "token=xyz"];

        let op_strat = prop_oneof![
            (0usize..4, any::<bool>()).prop_map(|(origin_idx, pre_existing)| Op::Read { origin_idx, pre_existing }),
            (0usize..4, prop::option::of(any::<bool>())).prop_map(|(origin_idx, has_httponly)| Op::Cookies { origin_idx, has_httponly }),
            (0usize..4, 0usize..4, 0usize..2).prop_map(|(origin_idx, path_idx, frag_idx)| Op::CheckOpen { origin_idx, path_idx, frag_idx }),
            (0usize..4, 0usize..4).prop_map(|(origin_idx, payload_idx)| Op::CheckType { origin_idx, payload_idx }),
            Just(Op::ConfirmLast),
            Just(Op::ConsumeLast),
        ];

        proptest!(|(ops in prop::collection::vec(op_strat, 1..40))| {
            let mut g = EgressGuard::default();
            let mut last_key: Option<String> = None;

            for op in ops {
                match op {
                    Op::Read { origin_idx, pre_existing } => {
                        let url = format!("{}/page", origins[origin_idx]);
                        g.note_read(&url, pre_existing);
                    }
                    Op::Cookies { origin_idx, has_httponly } => {
                        let before = g.sensitive_origins();
                        g.note_session_cookies(origins[origin_idx], has_httponly);
                        if has_httponly == Some(true) && !before.contains(origins[origin_idx])
                            && let Some(ref k) = last_key
                        {
                            prop_assert!(!g.confirmed.contains(k));
                        }
                    }
                    Op::CheckOpen { origin_idx, path_idx, frag_idx } => {
                        let url = format!("{}{}{}", origins[origin_idx], paths[path_idx], frags[frag_idx]);
                        let res = g.check(&EgressAction::Open { url: url.clone() });
                        let sensitive = g.sensitive_origins();
                        if !g.is_tainted() || (sensitive.len() == 1 && sensitive.contains(origins[origin_idx])) {
                            prop_assert!(res.is_none());
                        }
                        if let Some(hold) = res {
                            // Confirming this exact URL must never approve a different fragment on the same URL.
                            let alt_frag = frags[1 - frag_idx];
                            let alt_url = format!("{}{}{}", origins[origin_idx], paths[path_idx], alt_frag);
                            let alt_key = format!("open|{alt_url}");
                            if !g.confirmed.contains(&alt_key) {
                                let mut probe = g.clone();
                                probe.confirm(&hold.key);
                                let alt_res = probe.check(&EgressAction::Open { url: alt_url });
                                prop_assert!(alt_res.is_some());
                            }
                            last_key = Some(hold.key);
                        }
                    }
                    Op::CheckType { origin_idx, payload_idx } => {
                        let page_url = format!("{}/form", origins[origin_idx]);
                        let text = payloads[payload_idx].to_string();
                        let res = g.check(&EgressAction::Type { page_url, text });
                        let sensitive = g.sensitive_origins();
                        if !g.is_tainted() || (sensitive.len() == 1 && sensitive.contains(origins[origin_idx])) {
                            prop_assert!(res.is_none());
                        }
                        if let Some(hold) = res {
                            last_key = Some(hold.key);
                        }
                    }
                    Op::ConfirmLast => {
                        if let Some(ref k) = last_key {
                            g.confirm(k);
                        }
                    }
                    Op::ConsumeLast => {
                        if let Some(ref k) = last_key {
                            g.consume_confirmation(k);
                        }
                    }
                }
            }
        });
    }
}
