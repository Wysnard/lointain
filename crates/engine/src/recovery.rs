use super::*;

/// Parses CDP `Page.getNavigationHistory` JSON into `(current_index, entries)`.
pub fn parse_nav_history_result(json_text: &str) -> Option<(usize, Vec<NavHistoryEntry>)> {
    let v: serde_json::Value = serde_json::from_str(json_text).ok()?;
    let raw_entries = v.get("entries")?.as_array()?;
    let mut entries = Vec::with_capacity(raw_entries.len());
    for item in raw_entries {
        let id = item.get("id")?.as_i64().and_then(|n| i32::try_from(n).ok())?;
        let url = item.get("url").and_then(|u| u.as_str()).unwrap_or_default().to_string();
        let title = item.get("title").and_then(|t| t.as_str()).unwrap_or_default().to_string();
        entries.push(NavHistoryEntry { id, url, title });
    }
    if entries.is_empty() {
        return None;
    }
    let idx = v.get("currentIndex")?.as_i64()?;
    if idx < 0 {
        return None;
    }
    Some(((idx as usize).min(entries.len() - 1), entries))
}

/// True when a Chromium `cef_errorcode_t` represents a certificate, TLS/SSL, or security/policy
/// interstitial that must remain owned by Chromium rather than replaced by Lointain's recovery UI.
pub fn is_protected_security_error(code: i32, error_text: &str) -> bool {
    // Certificate errors (-200..-299) and certificate verifier/database changes.
    if (-299..=-200).contains(&code) || matches!(code, -714 | -716) {
        return true;
    }
    // SSL/TLS protocol, handshake, cipher, pinning, and CT errors.
    if matches!(
        code,
        -107 | -110 | -113 | -114 | -123 | -125 | -126 | -134 | -135 | -136 | -141 | -150 | -153
            | -156 | -159 | -164 | -167 | -168 | -169 | -171 | -172 | -177 | -181 | -182
    ) {
        return true;
    }
    // Security/policy blocks (client/extension block, HSTS/cleartext, unsafe port/redirect, CSP/ORB/admin blocks, insecure response).
    if matches!(code, -20 | -22 | -27 | -29 | -30 | -32 | -34 | -35 | -311 | -312 | -385 | -501) {
        return true;
    }
    let upper = error_text.trim().to_ascii_uppercase();
    upper.starts_with("ERR_CERT_")
        || upper.starts_with("ERR_SSL_")
        || upper.starts_with("ERR_INSECURE_")
        || upper.starts_with("ERR_BLOCKED_BY_")
        || upper.starts_with("ERR_UNSAFE_")
        || upper.starts_with("ERR_CLEARTEXT_")
        || upper.starts_with("ERR_CERTIFICATE_")
}

/// True when a Chromium load error should NOT trigger Lointain's page recovery view:
/// - `ERR_NONE` (0)
/// - `ERR_ABORTED` (-3): intentional user stop, replaced navigation, or navigation handed off to a download
/// - Any certificate / TLS / security interstitial ([`is_protected_security_error`]).
pub fn is_ignored_load_error(code: i32, error_text: &str) -> bool {
    code == 0 || code == -3 || is_protected_security_error(code, error_text)
}

/// True ONLY when Chromium reported genuine offline evidence (`ERR_INTERNET_DISCONNECTED` / `-106`).
pub fn is_offline_error(code: i32, error_text: &str) -> bool {
    code == -106 || error_text.trim().eq_ignore_ascii_case("ERR_INTERNET_DISCONNECTED")
}

/// Canonical Chromium error symbol for truthful technical details.
pub fn error_code_name(code: i32, error_text: &str) -> String {
    let known = match code {
        -2 => Some("ERR_FAILED"),
        -6 => Some("ERR_FILE_NOT_FOUND"),
        -7 => Some("ERR_TIMED_OUT"),
        -20 => Some("ERR_BLOCKED_BY_CLIENT"),
        -21 => Some("ERR_NETWORK_CHANGED"),
        -33 => Some("ERR_NETWORK_ACCESS_REVOKED"),
        -100 => Some("ERR_CONNECTION_CLOSED"),
        -101 => Some("ERR_CONNECTION_RESET"),
        -102 => Some("ERR_CONNECTION_REFUSED"),
        -103 => Some("ERR_CONNECTION_ABORTED"),
        -104 => Some("ERR_CONNECTION_FAILED"),
        -105 => Some("ERR_NAME_NOT_RESOLVED"),
        -106 => Some("ERR_INTERNET_DISCONNECTED"),
        -108 => Some("ERR_ADDRESS_INVALID"),
        -109 => Some("ERR_ADDRESS_UNREACHABLE"),
        -111 => Some("ERR_TUNNEL_CONNECTION_FAILED"),
        -118 => Some("ERR_CONNECTION_TIMED_OUT"),
        -130 => Some("ERR_PROXY_CONNECTION_FAILED"),
        -137 => Some("ERR_NAME_RESOLUTION_FAILED"),
        -138 => Some("ERR_NETWORK_ACCESS_DENIED"),
        -200 => Some("ERR_CERT_COMMON_NAME_INVALID"),
        -201 => Some("ERR_CERT_DATE_INVALID"),
        -202 => Some("ERR_CERT_AUTHORITY_INVALID"),
        -300 => Some("ERR_INVALID_URL"),
        -301 => Some("ERR_DISALLOWED_URL_SCHEME"),
        -302 => Some("ERR_UNKNOWN_URL_SCHEME"),
        -310 => Some("ERR_TOO_MANY_REDIRECTS"),
        -312 => Some("ERR_UNSAFE_PORT"),
        -320 => Some("ERR_INVALID_RESPONSE"),
        -324 => Some("ERR_EMPTY_RESPONSE"),
        -331 => Some("ERR_NETWORK_IO_SUSPENDED"),
        -370 => Some("ERR_INVALID_HTTP_RESPONSE"),
        -379 => Some("ERR_HTTP_RESPONSE_CODE_FAILURE"),
        -800 => Some("ERR_DNS_MALFORMED_RESPONSE"),
        -803 => Some("ERR_DNS_TIMED_OUT"),
        -817 => Some("ERR_DNS_SERVER_FAILURE"),
        -819 => Some("ERR_DNS_REFUSED"),
        _ => None,
    };
    if let Some(name) = known {
        return name.to_string();
    }
    let trimmed = error_text.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    if code != 0 {
        return format!("ERR_CODE_{code}");
    }
    String::new()
}

pub(crate) fn termination_status_summary(status: TerminationStatus) -> &'static str {
    use cef::sys::cef_termination_status_t as T;
    match *status.as_ref() {
        T::TS_PROCESS_WAS_KILLED => "The page process was terminated.",
        T::TS_PROCESS_CRASHED => "The page process crashed.",
        T::TS_PROCESS_OOM => "The page ran out of memory.",
        T::TS_LAUNCH_FAILED => "The page process failed to start.",
        T::TS_INTEGRITY_FAILURE => "The page process was terminated due to an integrity failure.",
        T::TS_EVICTED_FOR_MEMORY => "The page process was terminated to reclaim memory.",
        _ => "The page process ended unexpectedly.",
    }
}

#[cfg(test)]
mod recovery_tests {
    use crate::tab_page as tab;
    use super::*;

    #[test]
    fn certificate_and_security_interstitials_are_protected() {
        for code in [-200, -201, -202, -206, -207, -214, -107, -113, -150, -501, -20, -29, -30, -312] {
            assert!(is_protected_security_error(code, ""), "code {code} must be protected");
            assert!(is_ignored_load_error(code, ""), "code {code} must not trigger Lointain recovery");
        }
        assert!(is_protected_security_error(-20, "ERR_BLOCKED_BY_CLIENT"));
        assert_eq!(parse_nav_history_result(r#"{"currentIndex":-1,"entries":[{"id":1,"url":"https://a.example","title":"A"}]}"#), None);
        assert!(is_protected_security_error(-999, "ERR_CERT_AUTHORITY_INVALID"));
        assert!(is_protected_security_error(-999, "ERR_SSL_PROTOCOL_ERROR"));
        assert!(is_ignored_load_error(-3, "ERR_ABORTED"), "ERR_ABORTED (cancel/download) must be ignored");
        assert!(is_ignored_load_error(0, "ERR_NONE"), "ERR_NONE must be ignored");
    }

    #[test]
    fn ordinary_network_errors_trigger_recovery_and_only_disconnected_is_offline() {
        for (code, expected) in [
            (-105, "ERR_NAME_NOT_RESOLVED"),
            (-102, "ERR_CONNECTION_REFUSED"),
            (-118, "ERR_CONNECTION_TIMED_OUT"),
            (-109, "ERR_ADDRESS_UNREACHABLE"),
            (-324, "ERR_EMPTY_RESPONSE"),
        ] {
            assert!(!is_ignored_load_error(code, ""), "code {code} should trigger recovery");
            assert!(!is_offline_error(code, expected), "code {code} must not be classified as offline");
            assert_eq!(error_code_name(code, ""), expected);
        }
        assert!(!is_ignored_load_error(-106, ""));
        assert!(is_offline_error(-106, ""));
        assert!(is_offline_error(0, "ERR_INTERNET_DISCONNECTED"));
        assert_eq!(error_code_name(-106, ""), "ERR_INTERNET_DISCONNECTED");
    }

    #[test]
    fn recovery_detail_events_round_trip_without_breaking_legacy_traces() {
        let d = Event::LoadFailedDetail {
            tab: tab(3),
            url: "https://fieldnotes.travel/".into(),
            code: -105,
            error: "ERR_NAME_NOT_RESOLVED".into(),
        };
        assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&d).unwrap()).unwrap(), d);

        let c = Event::CrashedDetail {
            tab: tab(3),
            status: "The page process crashed.".into(),
            code: 11,
            error: String::new(),
        };
        assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&c).unwrap()).unwrap(), c);

        // Legacy trace events still deserialize cleanly.
        assert_eq!(
            serde_json::from_str::<Event>(r#"{"LoadFailed":[3,"http://127.0.0.1:1/nothing.html"]}"#).unwrap(),
            Event::LoadFailed(tab(3), "http://127.0.0.1:1/nothing.html".into())
        );
        assert_eq!(serde_json::from_str::<Event>(r#"{"Crashed":3}"#).unwrap(), Event::Crashed(tab(3)));
    }
}
