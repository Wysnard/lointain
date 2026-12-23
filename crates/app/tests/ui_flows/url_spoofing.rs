//! Addresses made to look like another site's: the host, the address pill, the link pill and Link
//! Preview name the real one.

use crate::common::*;
use lointain_core::link_preview as core_lp;
use lointain_core::link_status as core_ls;
use lointain_core::url as core_url;
use rune::{Key, Mods};

/// Scenario 6: Origin/URL spoofing checks across `url::host_str`, `url::display`,
/// `url::is_sign_in_page`, `link_preview::display_host`, and `link_status::format_link_url`.
#[test]
fn scenario_06_url_and_origin_spoofing() {
    // Backslash authority confusion (WHATWG treats `\` as authority terminator) & IPv6 literals
    assert_eq!(
        core_url::host_str("https://evil.com\\@apple.com/login"),
        Some("evil.com"),
        "url::host_str must treat backslash as authority terminator, not report apple.com"
    );
    assert_eq!(
        core_url::host_str("http://[::1]:8080/x"),
        Some("[::1]"),
        "url::host_str must preserve bracketed IPv6 hosts"
    );
    assert!(
        !core_url::is_sign_in_page("https://evil.com\\@accounts.google.com/"),
        "url::is_sign_in_page must not mistake backslash path for accounts.google.com"
    );

    // Embedded userinfo spoofing must never display fake host ahead of real host, while
    // non-authority schemes (mailto:, javascript:) remain intact.
    let disp = core_url::display("https://apple.com@evil.com/login");
    assert!(
        !disp.contains("apple.com@"),
        "url::display must strip userinfo credentials, got: {disp:?}"
    );
    assert_eq!(core_url::display("mailto:alice@example.com"), "mailto:alice@example.com");
    assert_eq!(core_url::display("javascript:alert('a@b')"), "javascript:alert('a@b')");

    // Unicode bidi override (U+202E RLO) & zero-width chars in host must be rejected/stripped,
    // while a bidi char in the path still parses as a web URL with a clean host.
    let rlo_url = "https://\u{202E}moc.elppa.evil.com/login";
    let lp_host = core_lp::display_host(rlo_url);
    assert!(
        !lp_host.contains('\u{202E}'),
        "link_preview::display_host must not preserve Unicode bidi override RLO, got: {lp_host:?}"
    );
    assert!(core_lp::parse_web_url("https://ev\u{200B}il.com/").is_none(), "zero-width char in host must be rejected");
    assert!(core_lp::is_web_url("https://example.com/\u{202E}file"), "bidi char in path must not break valid web URL");
    let url_disp = core_url::display(rlo_url);
    assert!(
        !url_disp.contains('\u{202E}'),
        "url::display must not preserve Unicode bidi override RLO, got: {url_disp:?}"
    );
    // ZWNJ (Persian) and ZWJ (emoji) in paths must remain intact
    assert_eq!(
        core_url::display("https://example.com/\u{200C}persian/👨\u{200D}👩\u{200D}👧"),
        "example.com/\u{200C}persian/👨\u{200D}👩\u{200D}👧",
        "url::display must preserve ZWNJ and ZWJ in paths"
    );

    // Link status pill must also strip userinfo, backslashes, and RLO
    let ls = core_ls::format_link_url("https://bank.com@evil.com/path").expect("valid link");
    assert_eq!(ls.host, "evil.com");
    let ls_bs = core_ls::format_link_url("https://evil.com\\@bank.com/").expect("valid link");
    assert_eq!(ls_bs.host, "evil.com");
    let ls_rlo = core_ls::format_link_url(rlo_url).expect("valid link");
    assert!(!ls_rlo.full_text().contains('\u{202E}'));

    // Rendered UI check: open an IPv6 URL in a headless runtime and verify the address pill
    // actually renders "[::1]" (not "[").
    let (s, _replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    type_text(&mut rt, "http://[::1]:8080/x");
    press(&mut rt, Key::Enter);
    rt.frame(1.0 / 60.0);
    let rendered = all_texts(&rt);
    assert!(
        rendered.iter().any(|t| t == "[::1]"),
        "rendered address pill must show [::1] for IPv6 URL, got: {rendered:?}"
    );
    assert_state_invariants(&rt.state, "scenario_06 rendered ipv6");
}

/// Scenario 23: Lookalike host & site-boundary spoofing checks (Chrome Web Store lookalikes,
/// subdomain confusion, userinfo, and backslash authority boundaries).
#[test]
fn scenario_23_lookalike_host_and_site_script_boundaries() {
    let lookalikes = [
        ("https://chromewebstore.google.com.evil.example/", "chromewebstore.google.com.evil.example"),
        ("https://chromewebstore.google.com@evil.example/", "evil.example"),
        ("https://evil.example\\@chromewebstore.google.com/", "evil.example"),
        ("https://accounts.google.com.evil.example/login", "accounts.google.com.evil.example"),
    ];
    for (url, expected_host) in lookalikes {
        assert_eq!(core_url::host_str(url), Some(expected_host), "host_str({url})");
        assert!(
            !core_lp::same_site(url, "https://chromewebstore.google.com/"),
            "lookalike {url} must not match same_site with chromewebstore.google.com"
        );
    }
    assert!(
        !core_url::is_sign_in_page("https://evil.example\\@accounts.google.com/"),
        "backslash lookalike must not trigger sign-in hint"
    );
}

#[test]
fn bug_01_ipv6_address_pill_shows_bracketed_host_not_open_bracket() {
    assert_eq!(core_url::host_str("http://[::1]:8080/x"), Some("[::1]"));
}

#[test]
fn bug_02_userinfo_stripped_while_preserving_mailto_and_javascript() {
    assert_eq!(core_url::display("https://apple.com@evil.com/login"), "evil.com/login");
    assert_eq!(core_url::display("mailto:alice@example.com"), "mailto:alice@example.com");
    assert_eq!(core_url::display("javascript:alert('a@b')"), "javascript:alert('a@b')");
}
