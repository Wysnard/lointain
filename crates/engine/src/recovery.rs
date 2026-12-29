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
            tab: 3,
            url: "https://fieldnotes.travel/".into(),
            code: -105,
            error: "ERR_NAME_NOT_RESOLVED".into(),
        };
        assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&d).unwrap()).unwrap(), d);

        let c = Event::CrashedDetail {
            tab: 3,
            status: "The page process crashed.".into(),
            code: 11,
            error: String::new(),
        };
        assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&c).unwrap()).unwrap(), c);

        // Legacy trace events still deserialize cleanly.
        assert_eq!(
            serde_json::from_str::<Event>(r#"{"LoadFailed":[3,"http://127.0.0.1:1/nothing.html"]}"#).unwrap(),
            Event::LoadFailed(3, "http://127.0.0.1:1/nothing.html".into())
        );
        assert_eq!(serde_json::from_str::<Event>(r#"{"Crashed":3}"#).unwrap(), Event::Crashed(3));
    }

    #[test]
    fn page_menu_command_validation_allows_root_and_extension_submenus_but_rejects_unsupported_submenus() {
        // Uses real Chromium 158.0.8127.108 RuntimeStyle::CHROME IDs observed on macOS editable
        // fields: root edit commands (50154 Undo, 50156 Select All, 50164 Language Settings),
        // extension root (49000) and nested submenus (49001 -> 49002..49007), plus macOS
        // TextServicesContextMenu submenus (103 Writing Direction, 100 Speech) whose separate
        // submenu delegates SIGTRAP if dispatched via root RunContextMenuCallback::cont(id).
        let items = vec![
            ContextMenuItem {
                command_id: 50154,
                label: "Undo".into(),
                enabled: false,
                checked: false,
                separator: false,
                submenu: vec![],
            },
            ContextMenuItem {
                command_id: 50156,
                label: "Select All".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![],
            },
            ContextMenuItem {
                command_id: 50164,
                label: "Language Settings".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![],
            },
            ContextMenuItem {
                command_id: -1,
                label: String::new(),
                enabled: false,
                checked: false,
                separator: true,
                submenu: vec![],
            },
            ContextMenuItem {
                command_id: 49000,
                label: "Single Ext Root".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![],
            },
            ContextMenuItem {
                command_id: 49001,
                label: "Multi Ext Submenu".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![
                    ContextMenuItem {
                        command_id: 49002,
                        label: "Ext Leaf One".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                    ContextMenuItem {
                        command_id: 49003,
                        label: "Ext Leaf Disabled".into(),
                        enabled: false,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                    ContextMenuItem {
                        command_id: 49004,
                        label: "Ext Nested Group".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![ContextMenuItem {
                            command_id: 49005,
                            label: "Ext Deep Leaf".into(),
                            enabled: true,
                            checked: true,
                            separator: false,
                            submenu: vec![],
                        }],
                    },
                    ContextMenuItem {
                        command_id: 49006,
                        label: "Ext Disabled Nested Group".into(),
                        enabled: false,
                        checked: false,
                        separator: false,
                        submenu: vec![ContextMenuItem {
                            command_id: 49007,
                            label: "Child Of Disabled Group".into(),
                            enabled: true,
                            checked: false,
                            separator: false,
                            submenu: vec![],
                        }],
                    },
                    // Non-extension command spoofed inside an extension submenu must still be rejected.
                    ContextMenuItem {
                        command_id: 105,
                        label: "Spoofed Non-Ext Child".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                ],
            },
            ContextMenuItem {
                command_id: 49010,
                label: "Disabled Root Ext Submenu".into(),
                enabled: false,
                checked: false,
                separator: false,
                submenu: vec![ContextMenuItem {
                    command_id: 49011,
                    label: "Child Of Disabled Root Ext".into(),
                    enabled: true,
                    checked: false,
                    separator: false,
                    submenu: vec![],
                }],
            },
            ContextMenuItem {
                command_id: 103,
                label: "Writing Direction".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![
                    ContextMenuItem {
                        command_id: 104,
                        label: "Default".into(),
                        enabled: true,
                        checked: true,
                        separator: false,
                        submenu: vec![],
                    },
                    ContextMenuItem {
                        command_id: 105,
                        label: "Left to Right".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                    ContextMenuItem {
                        command_id: 106,
                        label: "Right to Left".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                    // Extension-range ID inside a non-extension submenu must still be rejected.
                    ContextMenuItem {
                        command_id: 49099,
                        label: "Spoofed Ext Inside Native Submenu".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                ],
            },
            ContextMenuItem {
                command_id: 100,
                label: "Speech".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![
                    ContextMenuItem {
                        command_id: 101,
                        label: "Start Speaking".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                    ContextMenuItem {
                        command_id: 102,
                        label: "Stop Speaking".into(),
                        enabled: false,
                        checked: false,
                        separator: false,
                        submenu: vec![],
                    },
                ],
            },
        ];

        let allowed = collect_allowed_menu_commands(&items);
        assert!(allowed.contains(&50156), "enabled root Chrome Select All must be allowed");
        assert!(allowed.contains(&50164), "enabled root Language Settings must be allowed");
        assert!(allowed.contains(&49000), "enabled root extension leaf must be allowed");
        assert!(allowed.contains(&49002), "enabled nested extension leaf must be allowed");
        assert!(allowed.contains(&49005), "enabled deeply nested extension leaf must be allowed");

        assert!(!allowed.contains(&50154), "disabled root item must be rejected");
        assert!(!allowed.contains(&49001), "extension submenu container must never execute as leaf");
        assert!(!allowed.contains(&49003), "disabled nested extension leaf must be rejected");
        assert!(!allowed.contains(&49004), "nested extension submenu container must never execute as leaf");
        assert!(!allowed.contains(&49006), "disabled nested extension container must be rejected");
        assert!(!allowed.contains(&49007), "child of disabled nested extension submenu must be rejected");
        assert!(!allowed.contains(&49010), "disabled root extension submenu container must be rejected");
        assert!(!allowed.contains(&49011), "child of disabled root extension submenu must be rejected");
        assert!(!allowed.contains(&49099), "extension-range child inside non-extension submenu must be rejected");
        assert!(!allowed.contains(&103), "Writing Direction submenu container must be rejected");
        assert!(!allowed.contains(&104), "Writing Direction submenu leaf must be rejected");
        assert!(!allowed.contains(&105), "Writing Direction / spoofed non-ext leaf must be rejected");
        assert!(!allowed.contains(&106), "Writing Direction > Right to Left must be rejected");
        assert!(!allowed.contains(&100), "Speech submenu container must be rejected");
        assert!(!allowed.contains(&101), "Speech > Start Speaking must be rejected");
        assert!(!allowed.contains(&102), "Speech > Stop Speaking must be rejected");
        assert!(!allowed.contains(&117), "fabricated Alloy MENU_ID_SELECT_ALL must be rejected");
        assert!(!allowed.contains(&-1), "separator sentinel must be rejected");

        // Matching req + allowed root or extension leaf -> Execute.
        for ok_id in [50156, 50164, 49000, 49002, 49005] {
            assert_eq!(resolve_page_menu_command(Some((7, &allowed)), 7, ok_id), PageMenuDispatch::Execute(ok_id));
            assert!(is_valid_menu_command(&items, ok_id));
        }
        // Matching req + fabricated/disabled/disabled-ancestor/submenu-container/non-ext-submenu -> Cancel.
        for bad in [117, 50154, 49001, 49003, 49004, 49006, 49007, 49010, 49011, 49099, 103, 104, 105, 106, 100, 101, 102] {
            assert_eq!(
                resolve_page_menu_command(Some((7, &allowed)), 7, bad),
                PageMenuDispatch::Cancel,
                "command {bad} must cancel instead of executing"
            );
            assert!(!is_valid_menu_command(&items, bad));
        }
        // Stale req or already dismissed/consumed -> IgnoreStale.
        assert_eq!(resolve_page_menu_command(Some((8, &allowed)), 7, 49002), PageMenuDispatch::IgnoreStale);
        assert_eq!(resolve_page_menu_command(None, 7, 49002), PageMenuDispatch::IgnoreStale);
    }

    #[test]
    fn switcher_key_down_classification_intercepts_before_cef_suppresses_keyup() {
        assert_eq!(
            classify_switcher_key_down(false, MAC_VK_TAB, true, false, false, true),
            SwitcherKeyAction::StartAndStep { reverse: false }
        );
        assert_eq!(
            classify_switcher_key_down(false, MAC_VK_TAB, true, true, false, true),
            SwitcherKeyAction::StartAndStep { reverse: true }
        );
        assert_eq!(
            classify_switcher_key_down(false, MAC_VK_TAB, true, false, false, false),
            SwitcherKeyAction::Pass,
            "unbound Ctrl+Tab must pass through to the page"
        );
        assert_eq!(
            classify_switcher_key_down(false, MAC_VK_TAB, false, false, false, true),
            SwitcherKeyAction::Pass,
            "plain Tab must pass through to the page"
        );
        assert_eq!(
            classify_switcher_key_down(true, MAC_VK_TAB, true, true, false, false),
            SwitcherKeyAction::Step { reverse: true }
        );
        assert_eq!(
            classify_switcher_key_down(true, MAC_VK_ESCAPE, true, false, false, false),
            SwitcherKeyAction::Cancel
        );
        assert_eq!(
            classify_switcher_key_down(true, MAC_VK_RETURN, true, false, false, false),
            SwitcherKeyAction::Commit
        );
        assert_eq!(
            classify_switcher_key_down(true, MAC_VK_LEFT, true, false, false, false),
            SwitcherKeyAction::Step { reverse: true }
        );
        assert_eq!(
            classify_switcher_key_down(true, MAC_VK_RIGHT, true, false, false, false),
            SwitcherKeyAction::Step { reverse: false }
        );
        assert_eq!(
            classify_switcher_key_down(true, MAC_VK_TAB, true, false, true, true),
            SwitcherKeyAction::Pass,
            "Cmd/Alt chords must not hijack switcher"
        );
    }

    #[test]
    fn modifier_ledger_balances_ctrl_and_shift_across_all_switcher_and_focus_sequences() {
        const P1: isize = 101;
        const P2: isize = 102;
        const OVERLAY: isize = 200;

        // T5: Ctrl+Shift+Tab on P1, release Ctrl BEFORE Shift, switch to P2, then release Shift.
        let mut m = ModifierLedger::default();
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_SHIFT, true, true),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        // Ctrl released on P1 while Shift still held -> P1 gets native Ctrl keyup.
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_CONTROL, false, true),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        // Commit hides P1 -> flushes held Shift cleanly to P1 before hiding.
        assert_eq!(
            m.flush_window(P1),
            vec![SyntheticFlags { target_window: P1, key_code: MAC_VK_SHIFT, ctrl: false, shift: false }]
        );
        // Physical Shift release arrives at newly focused P2 -> suppressed (zero orphan on P2!).
        assert_eq!(
            m.on_flags_changed(P2, true, MAC_VK_SHIFT, false, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: true }
        );
        assert_eq!(m, ModifierLedger::default());

        // T5 variant (split view, P1 NOT hidden when Shift releases on P2): forwards Shift up to P1, suppresses P2.
        let mut m = ModifierLedger::default();
        m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false);
        m.on_flags_changed(P1, true, MAC_VK_SHIFT, true, true);
        m.on_flags_changed(P1, true, MAC_VK_CONTROL, false, true);
        assert_eq!(
            m.on_flags_changed(P2, true, MAC_VK_SHIFT, false, false),
            FlagsDecision {
                synthesize: vec![SyntheticFlags { target_window: P1, key_code: MAC_VK_SHIFT, ctrl: false, shift: false }],
                suppress_incoming: true,
            }
        );

        // T6: Hold Ctrl on P2, overlay opens, press Shift on overlay, release Ctrl on overlay,
        // commit returns to P2, release Shift on P2.
        let mut m = ModifierLedger::default();
        assert_eq!(
            m.on_flags_changed(P2, true, MAC_VK_CONTROL, true, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        // Shift pressed while overlay holds focus -> P2 never saw Shift down.
        assert_eq!(
            m.on_flags_changed(OVERLAY, false, MAC_VK_SHIFT, true, true),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        // Ctrl released while overlay holds focus -> synthesizes Ctrl up to P2 with shift=false!
        assert_eq!(
            m.on_flags_changed(OVERLAY, false, MAC_VK_CONTROL, false, true),
            FlagsDecision {
                synthesize: vec![SyntheticFlags { target_window: P2, key_code: MAC_VK_CONTROL, ctrl: false, shift: false }],
                suppress_incoming: false,
            }
        );
        // Shift released after focus returns to P2 -> suppressed (zero orphan Shift up on P2!).
        assert_eq!(
            m.on_flags_changed(P2, true, MAC_VK_SHIFT, false, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: true }
        );

        // T7: Hold Ctrl on P2, overlay opens, Return commits to P1 (hiding P2), then release Ctrl on P1.
        let mut m = ModifierLedger::default();
        m.on_flags_changed(P2, true, MAC_VK_CONTROL, true, false);
        // P2 hides on commit -> flushes Ctrl up to P2 while P2 is still visible.
        assert_eq!(
            m.flush_window(P2),
            vec![SyntheticFlags { target_window: P2, key_code: MAC_VK_CONTROL, ctrl: false, shift: false }]
        );
        // Ctrl released later over newly focused P1 -> suppressed (zero orphan Ctrl up on P1!).
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_CONTROL, false, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: true }
        );

        // Cancel (Escape): Ctrl down on P1, overlay opens, Shift pressed on overlay, Esc cancels
        // back to P1, then Shift released on P1 (suppressed!), then Ctrl released on P1 (balanced!).
        let mut m = ModifierLedger::default();
        m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false);
        m.on_flags_changed(OVERLAY, false, MAC_VK_SHIFT, true, true);
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_SHIFT, true, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: true }
        );
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_CONTROL, false, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );

        // KeyUp guard: overlapping Tab + Return consumed by switcher never leak to page windows.
        let mut guard = SwitcherKeyupGuard::default();
        guard.record_down(MAC_VK_TAB);
        guard.record_down(MAC_VK_RETURN);
        assert!(guard.take_up(MAC_VK_TAB, true), "consumed Tab keyup must not leak to page");
        assert!(guard.take_up(MAC_VK_RETURN, true), "consumed Return keyup must not leak to page");
        assert!(!guard.take_up(MAC_VK_TAB, true), "subsequent normal Tab keyup must pass");

        // T14: Control held on P1, app resigns active (Finder in front), Control released in Finder,
        // user returns to P1 and presses Shift+P -> resign-active flushed Control cleanly, so Shift
        // down/up sees zero stale Control and zero invented flags.
        let mut m = ModifierLedger::default();
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        assert_eq!(
            m.flush_all(),
            vec![SyntheticFlags { target_window: P1, key_code: MAC_VK_CONTROL, ctrl: false, shift: false }]
        );
        assert_eq!(m, ModifierLedger::default());
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_SHIFT, false, true),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        assert_eq!(
            m.on_flags_changed(P1, true, MAC_VK_SHIFT, false, false),
            FlagsDecision { synthesize: vec![], suppress_incoming: false }
        );
        assert_eq!(m, ModifierLedger::default());

        // Stale-modifier reconciliation without resign-active: even if Control was somehow cleared
        // outside Lointain without resign-active firing, a subsequent Shift down/up with ctrl_flag=false
        // reconciles Control up cleanly and NEVER invents ctrl=true on any synthetic event.
        let mut m = ModifierLedger::default();
        m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false);
        let d_down = m.on_flags_changed(P1, true, MAC_VK_SHIFT, false, true);
        assert_eq!(
            d_down,
            FlagsDecision {
                synthesize: vec![SyntheticFlags { target_window: P1, key_code: MAC_VK_CONTROL, ctrl: false, shift: false }],
                suppress_incoming: false,
            }
        );
        let d_up = m.on_flags_changed(P1, true, MAC_VK_SHIFT, false, false);
        assert_eq!(d_up, FlagsDecision { synthesize: vec![], suppress_incoming: false });
        assert_eq!(m, ModifierLedger::default());

        // Never-invent-flags property: if a real event has ctrl_flag=false (or shift_flag=false),
        // no synthesized event may ever set ctrl=true (or shift=true).
        for &(ctrl_owner, shift_owner) in &[(None, None), (Some(P1), None), (None, Some(P1)), (Some(P1), Some(P1)), (Some(P1), Some(P2))] {
            for &(target, is_page) in &[(P1, true), (P2, true), (OVERLAY, false)] {
                for &vk in &[MAC_VK_CONTROL, MAC_VK_RIGHT_CONTROL, MAC_VK_SHIFT, MAC_VK_RIGHT_SHIFT, 55 /* Cmd */] {
                    for &cf in &[false, true] {
                        for &sf in &[false, true] {
                            let mut ledger = ModifierLedger {
                                ctrl: ctrl_owner.map(|window| HeldMod { window, key_code: MAC_VK_CONTROL }),
                                shift: shift_owner.map(|window| HeldMod { window, key_code: MAC_VK_SHIFT }),
                            };
                            let dec = ledger.on_flags_changed(target, is_page, vk, cf, sf);
                            for syn in &dec.synthesize {
                                if !cf {
                                    assert!(!syn.ctrl, "must never invent ctrl=true when real ctrl_flag=false: {syn:?}");
                                }
                                if !sf {
                                    assert!(!syn.shift, "must never invent shift=true when real shift_flag=false: {syn:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
