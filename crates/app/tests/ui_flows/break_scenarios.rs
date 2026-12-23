//! 20 adversarial UI scenarios trying to break Lointain as a real user would through the UI,
//! plus a deterministic seeded cross-feature fuzz scenario.
//!
//! Covers privacy/isolation boundaries (#1–#5), origin/URL spoofing and privileged surfaces
//! (#6–#9), AppKit/CEF/Rune window & overlay lifecycle races (#10–#15), and input, persistence,
//! and layout edge cases (#16–#20).
//!
//! ## How to run
//! ```sh
//! cargo test -p lointain --test ui_flows -- break_scenarios::
//! ```
//!
//! ## Honest headless limits
//! These tests drive the real Rune UI (`Runtime<State>`), keymap, pointer/drag/swipe handlers,
//! `lointain_core` parsers/model, and engine `Replay` seam headlessly. They do not launch the live
//! `.app` WindowServer compositor or live Chromium C++ renderer processes, so macOS WindowServer
//! z-ordering and Chromium C++ memory corruption remain outside headless scope.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

use crate::common::*;
use lointain::state::{BarMode, State};
use lointain_core::agent_run::{self, Runs as AgentRuns};
use lointain_core::bookmark_import as core_bm;
use lointain_core::commands::Action;
use lointain_core::config::Config;
use lointain_core::ext_manage::ExtOp;
use lointain_core::keys::Keymap;
use lointain_core::link_preview as core_lp;
use lointain_core::link_status as core_ls;
use lointain_core::model::{Section, Side};
use lointain_core::url as core_url;
use lointain_engine::{Download, DownloadState, Event};
use lointain_engine::seam::{Command, Replay};
use rune::{GesturePhase, Key, KeyEvent, Mods, PhysicalInput, Tx, WheelEvent};

fn cmd(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods { cmd: true, ..Mods::default() },
    }
}

fn cmd_shift(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods { cmd: true, shift: true, ..Mods::default() },
    }
}

fn assert_state_invariants(s: &State, ctx: &str) {
    assert!(s.b.space(s.b.active_space).is_some(), "{ctx}: active_space missing");
    for sp in &s.b.spaces {
        if let Some(a) = sp.active {
            assert!(s.b.tab(a).is_some(), "{ctx}: space {:?} active tab {:?} missing", sp.id, a);
            assert!(sp.contains(a), "{ctx}: space {:?} active tab {:?} not in space", sp.id, a);
        }
        for pair in &sp.splits {
            assert_ne!(pair.a, pair.b, "{ctx}: degenerate split pair {:?}", pair);
            assert!(sp.contains(pair.a) && sp.contains(pair.b), "{ctx}: split outside space");
            assert!(s.b.tab(pair.a).is_some() && s.b.tab(pair.b).is_some(), "{ctx}: split missing tab");
        }
    }
    let bar_users = [
        ("bar", s.bar.open),
        ("confirm", s.confirm.is_some()),
        ("switcher", s.switcher.is_visible()),
        ("tab_menu", s.tab_menu.is_some()),
        ("page_menu", s.page_menu.is_some()),
    ];
    let active: Vec<&str> = bar_users.iter().filter(|(_, on)| *on).map(|(n, _)| *n).collect();
    assert!(active.len() <= 1, "{ctx}: overlapping bar-overlay modals: {active:?}");
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn replay_state() -> (State, Rc<RefCell<Replay>>, TempDirGuard) {
    let (engine, replay) = Replay::shared(vec![]);
    let dir = std::env::temp_dir().join(format!(
        "lointain-break-{}",
        std::thread::current().name().unwrap_or("test").replace("::", "-")
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let guard = TempDirGuard(dir.clone());
    let cfg = Config::default();
    let mut s = State::with(
        dir,
        cfg.clone(),
        lointain_core::theme::Theme::default_theme(),
        lointain_core::Browser::first_run(&cfg.spaces),
        vec![],
        Default::default(),
        engine,
    );
    s.set_keymap(Default::default());
    s.bar_inline = true;
    // Simulate Chromium finished booting so page creation & jar commands fire normally.
    let mut tx = Tx::default();
    s.on_engine(Event::Ready, &mut tx);
    (s, replay, guard)
}

// =================================================================================================
// I. Privacy & Isolation Boundaries (#1 - #5)
// =================================================================================================

/// Scenario 1: Private Night -> Normal Space promotion via Link Preview must never leak private
/// URLs into history, recents, or a normal Space's RequestContext.
#[test]
fn scenario_01_private_night_link_preview_isolation() {
    let (s, replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));

    // Open Private Night via Shift+Cmd+N
    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, shift: true, ..Mods::default() });
    assert!(rt.state.b.in_private(), "Shift+Cmd+N must enter Private Night");

    let mut tx = Tx::default();
    rt.state.open_tab("https://secret-bank.example/dashboard");
    let priv_tab = rt.state.b.current().active.expect("private tab created");
    rt.state.open_link_preview(Some(priv_tab), "https://secret-partner.example/oauth", true, &mut tx);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.link_preview.as_ref().is_some_and(|p| p.private));

    // End Private Night while Link Preview is still open
    rt.state.end_private();
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.b.in_private(), "Private Night ended");
    assert!(rt.state.link_preview.is_none(), "ending Private Night must dismiss private Link Preview");

    // Promote should now be a no-op; history must contain neither private URL
    assert!(rt.state.promote_link_preview(&mut tx).is_none());
    for h in &rt.state.history {
        assert!(!h.url.contains("secret-bank.example"), "private tab leaked into history");
        assert!(!h.url.contains("secret-partner.example"), "private preview leaked into history");
    }
    let sent = &replay.borrow().sent;
    assert!(sent.iter().any(|c| matches!(c, Command::CreatePrivateTab { .. })));
    assert!(sent.iter().any(|c| matches!(c, Command::EndPrivate)));
    assert_state_invariants(&rt.state, "scenario_01");
}

/// Scenario 2: External App URL handoff (`QuickPreview`) while Private Night is active must stay
/// in a normal Space's cookie jar and never promote into Private Night.
#[test]
fn scenario_02_external_url_handoff_while_private_active() {
    let (s, replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let normal_sp = rt.state.b.active_space;
    let normal_jar = rt.state.b.space_jar(normal_sp).unwrap();

    // Enter Private Night
    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, shift: true, ..Mods::default() });
    assert!(rt.state.b.in_private());

    // Deliver external macOS Open URL event
    let mut tx = Tx::default();
    rt.state.open_quick_preview("https://external-docs.example/guide", &mut tx);
    rt.frame(1.0 / 60.0);
    let q = rt.state.quick_preview.as_ref().expect("QuickPreview opened");
    assert_eq!(q.jar, normal_jar.0, "QuickPreview must use normal Space's jar, never private");

    // Promote QuickPreview -> must land in normal Space, not Private Space
    let promoted = rt.state.promote_quick_preview(&mut tx).expect("QuickPreview promoted");
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.b.is_private(promoted), "promoted external link must not be private");
    assert_eq!(rt.state.b.tab(promoted).unwrap().space, normal_sp);
    assert!(
        !replay.borrow().sent.iter().any(|c| matches!(c, Command::CreatePrivateTab { url, .. } if url.contains("external-docs.example"))),
        "external URL must never open in Private RequestContext"
    );
    assert_state_invariants(&rt.state, "scenario_02");
}

/// Scenario 3: Space Cookie Jar cross-contamination during mid-load moves and undo close.
#[test]
fn scenario_03_space_cookie_jar_move_and_undo() {
    let (s, replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let sp1 = rt.state.b.active_space;
    let jar1 = rt.state.b.space_jar(sp1).unwrap();

    // Switch to Space 2 (first_run starts with 2 spaces)
    let sp2 = rt.state.b.spaces[1].id;
    let jar2 = rt.state.b.space_jar(sp2).unwrap();
    assert_ne!(sp1, sp2);
    assert_ne!(jar1, jar2, "each Space must have its own cookie jar");

    // Open a tab in Space 1 via real Command Bar input (Cmd+T -> URL -> Enter)
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    type_text(&mut rt, "https://work-mail.example/inbox");
    press(&mut rt, Key::Enter);
    let tab = rt.state.b.current().active.expect("tab created");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.tab_jar(tab), Some(jar1));

    // Move tab to Space 2 via the real Command Bar ("Move tab to <Space 2>") so hold_move ->
    // AskBusy -> run_move -> rehome_pages runs end-to-end.
    let sp2_name = rt.state.b.space(sp2).unwrap().name.clone();
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    type_text(&mut rt, &format!("Move tab to {sp2_name}"));
    press(&mut rt, Key::Enter);
    rt.frame(1.0 / 60.0);
    // Answer the AskBusy question (not busy) so the real move completes
    let ask_req = {
        replay.borrow().sent.iter().rev().find_map(|c| match c {
            Command::AskBusy { tab: k, req } if *k == tab.0 => Some(*req),
            _ => None,
        })
    };
    if let Some(req) = ask_req {
        replay.borrow_mut().deliver(Event::Busy { tab: tab.0, req, busy: false });
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
    }
    assert_eq!(rt.state.b.tab(tab).unwrap().space, sp2, "Command Bar Move tab must move tab into Space 2");
    assert_eq!(rt.state.b.tab_jar(tab), Some(jar2));

    // Switch to Space 2 via Opt+Cmd+Right so the rehomed tab is shown and recreated in jar2
    if rt.state.b.active_space != sp2 {
        send_key(&mut rt, Key::Right, Mods { cmd: true, alt: true, ..Mods::default() });
    }
    rt.state.select(tab);
    rt.frame(1.0 / 60.0);

    {
        let sent = &replay.borrow().sent;
        assert!(
            sent.iter().any(|c| matches!(c, Command::CreateTab { tab: k, jar, .. } if *k == tab.0 && *jar == jar2.0)),
            "rehome_pages + select must recreate the page in Space 2's jar ({:?}), sent: {:?}",
            jar2,
            sent
        );
    }

    // Close the moved tab in Space 2, switch to Space 1 via Opt+Cmd+Left, reopen with Shift+Cmd+T
    send_key(&mut rt, Key::Command('w'), Mods { cmd: true, ..Mods::default() });
    send_key(&mut rt, Key::Left, Mods { cmd: true, alt: true, ..Mods::default() });
    assert_eq!(rt.state.b.active_space, sp1);
    let sent_before_reopen = replay.borrow().sent.len();
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, shift: true, ..Mods::default() });
    rt.frame(1.0 / 60.0);
    let reopened = rt.state.b.current().active.expect("reopened tab exists");
    let reopened_space = rt.state.b.tab(reopened).unwrap().space;
    let expected_jar = rt.state.b.space_jar(reopened_space).unwrap();
    assert_eq!(
        rt.state.b.tab_jar(reopened),
        Some(expected_jar),
        "reopened tab must always match its containing Space's jar"
    );
    {
        let new_cmds = &replay.borrow().sent[sent_before_reopen..];
        assert!(
            new_cmds.contains(&Command::PromoteTab { from: lointain_engine::HELD_BASE + 1, to: reopened.0 })
                && rt.state.page_jars.get(&reopened) == Some(&Some(expected_jar)),
            "reopened tab must take its own page back, in its Space's jar ({:?}), got: {:?}",
            expected_jar,
            new_cmds
        );
    }
    assert_state_invariants(&rt.state, "scenario_03");
}

/// Scenario 4: Deleting a Space must retire its jar forever so a newly created Space with the same
/// name gets a fresh jar and never inherits the deleted Space's logins.
#[test]
fn scenario_04_space_delete_retires_jar_and_never_reuses() {
    let (s, replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let mut tx = Tx::default();

    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, ..Mods::default() });
    let sp2 = rt.state.b.active_space;
    let sp2_name = rt.state.b.current().name.clone();
    let jar2 = rt.state.b.space_jar(sp2).unwrap();
    rt.state.open_tab("https://banking.example/account");
    rt.frame(1.0 / 60.0);

    // Delete Space 2
    rt.state.run(Action::DeleteSpace, &mut tx);
    assert!(rt.state.b.space(sp2).is_some());
    assert!(rt.state.accept_confirm(&mut tx));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.space(sp2).is_none(), "Space 2 must be deleted");
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(c, Command::DropJar(j) if *j == jar2.0)),
        "deleting Space 2 must send DropJar({:?})",
        jar2
    );

    // Create a new Space with the exact same name -> must get a strictly newer jar
    let sp3 = rt.state.b.new_space(&sp2_name);
    let jar3 = rt.state.b.space_jar(sp3).unwrap();
    assert_ne!(jar3, jar2, "new Space must never reuse a deleted Space's jar");
    assert_state_invariants(&rt.state, "scenario_04");
}

/// Scenario 5: Downloads drawer edge cases — NFD Unicode / `#` / `?` filenames, missing file on
/// disk, and file URL round-trip safety (no NUL or newline injection).
#[test]
fn scenario_05_downloads_drawer_and_file_url_safety() {
    // Path with NFD Unicode, spaces, `#`, `?` must round-trip cleanly without raw unescaped `#`/`?`
    let weird_path = "/tmp/cafe\u{0301} #1?v=2.pdf";
    let encoded = core_url::file_url_from_path(weird_path).expect("valid POSIX path");
    assert!(encoded.starts_with("file:///tmp/"));
    assert!(!encoded.contains('#'), "raw `#` must be percent-encoded in file:// URL: {encoded}");
    assert!(!encoded.contains('?'), "raw `?` must be percent-encoded in file:// URL: {encoded}");
    assert_eq!(core_url::file_path_from_url(&encoded).as_deref(), Some(weird_path));

    // Reject control/NUL/newline paths
    assert!(core_url::file_url_from_path("/tmp/bad\0name.txt").is_none());
    assert!(core_url::file_url_from_path("/tmp/bad\nname.txt").is_none());
    assert!(core_url::file_path_from_url("file:///tmp/bad%00name.txt").is_none());

    // Simulate a finished download whose file does not exist on disk in the UI
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let mut tx = Tx::default();
    rt.state.on_engine(
        Event::Download(Download {
            id: 77,
            name: "cafe\u{0301} #1.pdf".into(),
            url: "https://example.com/cafe%CC%81%20%231.pdf".into(),
            path: "/tmp/lointain-nonexistent-file-for-break-test.pdf".into(),
            received: 1024,
            total: 1024,
            speed: 0,
            state: DownloadState::Done,
            private: false,
        }),
        &mut tx,
    );
    // Open Downloads drawer via real Command Bar (Cmd+T -> "Downloads" -> Enter)
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    type_text(&mut rt, "Downloads");
    press(&mut rt, Key::Enter);
    for _ in 0..20 {
        rt.frame(1.0 / 30.0);
    }
    assert!(rt.state.downloads_drawer.open, "Downloads drawer must be open");
    assert!(rt.state.downloads.iter().any(|d| d.id == 77 && d.state == DownloadState::Done));
    let drawer_texts = all_texts(&rt);
    assert!(
        drawer_texts.iter().any(|t| t.contains("cafe\u{0301} #1.pdf")),
        "Downloads drawer must render the filename, got: {drawer_texts:?}"
    );
    assert!(
        !drawer_texts.iter().any(|t| t.contains("/tmp/lointain-nonexistent")),
        "Downloads drawer must not leak raw local filesystem paths into UI text"
    );
    assert_state_invariants(&rt.state, "scenario_05");
}

// =================================================================================================
// II. Phishing, Spoofing & Privileged Surfaces (#6 - #9)
// =================================================================================================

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

/// Scenario 7: Untrusted web page navigation to internal `lointain://` or `chrome://extensions`
/// must be blocked or safely redirected without exposing raw Chromium extension internals.
#[test]
fn scenario_07_internal_scheme_boundary() {
    let (s, _replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let mut tx = Tx::default();
    rt.state.open_tab("https://untrusted.example/");
    let tab = rt.state.b.current().active.expect("tab created");
    let count_before = rt.state.b.tabs.len();

    // Untrusted page tries window.open("lointain://settings") -> must be ignored
    rt.state.on_engine(
        Event::OpenTab {
            from: tab.0,
            url: "lointain://settings".into(),
            foreground: true,
            private: false,
        },
        &mut tx,
    );
    assert_eq!(rt.state.b.tabs.len(), count_before, "web page must not open lointain://settings");

    // Untrusted page tries to open Link Preview to lointain://settings or file:///etc/passwd
    rt.state.open_link_preview(Some(tab), "lointain://settings", false, &mut tx);
    assert!(rt.state.link_preview.is_none(), "Link Preview must reject lointain://");
    rt.state.open_link_preview(Some(tab), "file:///etc/passwd", false, &mut tx);
    assert!(rt.state.link_preview.is_none(), "Link Preview must reject file://");

    // Even if a live Link Preview tries to redirect to lointain://settings, E::Url must not adopt it
    // and promoting it must stay on the original web URL.
    rt.state.open_link_preview(Some(tab), "https://untrusted.example/start", false, &mut tx);
    let lp_key = rt.state.link_preview.as_ref().unwrap().key;
    rt.state.on_engine(Event::Url(lp_key, "lointain://settings".into()), &mut tx);
    assert!(
        !core_url::is_internal(&rt.state.link_preview.as_ref().unwrap().url),
        "Link Preview must not adopt internal lointain:// URL on navigation"
    );
    let promoted_lp = rt.state.promote_link_preview(&mut tx).expect("web preview promotes");
    assert_eq!(rt.state.b.tab(promoted_lp).unwrap().url, "https://untrusted.example/start");

    // Same for QuickPreview
    rt.state.open_quick_preview("https://untrusted.example/start", &mut tx);
    let qp_key = rt.state.quick_preview.as_ref().unwrap().key;
    rt.state.on_engine(Event::Url(qp_key, "lointain://settings".into()), &mut tx);
    assert!(
        !core_url::is_internal(&rt.state.quick_preview.as_ref().unwrap().url),
        "QuickPreview must not adopt internal lointain:// URL on navigation"
    );
    let promoted_qp = rt.state.promote_quick_preview(&mut tx).expect("web quick preview promotes");
    assert_eq!(rt.state.b.tab(promoted_qp).unwrap().url, "https://untrusted.example/start");
    assert_state_invariants(&rt.state, "scenario_07");
}

/// Scenario 8: Overlay z-order & mutual exclusion when Site Info, Command Bar, Confirm, and
/// Sidebar Toggle collide.
#[test]
fn scenario_08_overlay_z_order_and_modal_exclusivity() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let mut tx = Tx::default();

    // Open Site Info, then open Command Bar (Cmd+T) -> Site Info must close
    rt.state.toggle_site_info(&mut tx);
    rt.frame(1.0 / 60.0);
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open);
    assert!(rt.state.site_info.is_none(), "opening Command Bar must close Site Info");
    assert_state_invariants(&rt.state, "scenario_08 after bar");

    let sp = rt.state.b.active_space;
    assert!(rt.state.open_archive_space_popup(sp, None, &mut tx), "archive confirm popup opens");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm.is_some());
    assert!(!rt.state.bar.open, "confirm popup must close command bar");
    assert_state_invariants(&rt.state, "scenario_08 after confirm");

    // Toggle sidebar while confirm is open, then Escape to dismiss
    send_key(&mut rt, Key::Command('s'), Mods { cmd: true, ..Mods::default() });
    press(&mut rt, Key::Escape);
    assert!(rt.state.confirm.is_none(), "Escape must dismiss confirm modal cleanly");
    assert_state_invariants(&rt.state, "scenario_08 end");
}

/// Scenario 9: Extension bridge (`ext_bridge`) crash & queue recovery when manager page dies mid-flight.
#[test]
fn scenario_09_extension_bridge_crash_and_recovery() {
    let (s, replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let mut tx = Tx::default();

    // Queue two extension operations -> triggers hidden MANAGER page creation
    rt.state.ext_request(ExtOp::Refresh, None);
    rt.state.ext_request(ExtOp::SetEnabled { id: "fakeext".into(), on: false }, None);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.ext_bridge.page, lointain::ext_bridge::Page::Loading);
    assert!(
        replay.borrow().sent.iter().any(|c| matches!(c, Command::CreateTab { tab, .. } if *tab == lointain_engine::MANAGER)),
        "ext_request must create hidden MANAGER page"
    );

    // Manager page finishes loading, then crashes mid-flight!
    rt.state.on_engine(
        Event::Loading { tab: lointain_engine::MANAGER, loading: false, back: false, forward: false, secure: true },
        &mut tx,
    );
    rt.state.on_engine(Event::Crashed(lointain_engine::MANAGER), &mut tx);
    rt.frame(1.0 / 60.0);

    // Bridge must not deadlock: page resets to Closed and a new request recovers cleanly
    assert_eq!(rt.state.ext_bridge.page, lointain::ext_bridge::Page::Closed);
    assert!(!rt.state.ext_bridge.waiting(), "crashed manager must fail/drain inflight & queued ops, not hang");
    rt.state.ext_request(ExtOp::Refresh, None);
    assert_eq!(rt.state.ext_bridge.page, lointain::ext_bridge::Page::Loading);
    assert_state_invariants(&rt.state, "scenario_09");
}

// =================================================================================================
// III. AppKit / CEF / Rune Window Lifecycle & Crash Hunting (#10 - #15)
// =================================================================================================

/// Scenario 10: Rapid multi-overlay teardown race (Find + Command Bar + Confirm + Link Preview + Close Tab).
#[test]
fn scenario_10_multi_overlay_teardown_race() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let mut tx = Tx::default();

    // Open Find, then Confirm, then Link Preview
    send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find);
    assert_state_invariants(&rt.state, "after find");

    let sp = rt.state.b.active_space;
    assert!(rt.state.open_archive_space_popup(sp, None, &mut tx), "archive confirm popup opens");
    rt.frame(1.0 / 60.0);
    assert_state_invariants(&rt.state, "after confirm");

    // Open Link Preview via real Event::LinkPreview and run rapid Cmd+T, Esc, Cmd+W, Shift+Cmd+T cascade
    let active = rt.state.b.current().active.unwrap();
    rt.state.on_engine(
        Event::LinkPreview { from: active.0, url: "https://example.com/article".into(), private: false },
        &mut tx,
    );
    rt.frame(1.0 / 60.0);
    assert!(rt.state.link_preview.is_some());
    assert_state_invariants(&rt.state, "after link_preview");

    for ev in [cmd('t'), KeyEvent { key: Key::Escape, mods: Mods::default() }, cmd('w'), cmd_shift('t')] {
        rt.key(ev);
        rt.frame(1.0 / 60.0);
        assert_state_invariants(&rt.state, "cascade");
    }

    // Verify dismissing a MoveBusy confirm quietly via real Ctrl+Tab switcher drains queued_moves
    // (previously stranded the queue across all 7 callers of dismiss_confirm_quiet!).
    let (s2, r2, _guard2) = replay_state();
    let mut rt2 = runtime_for(s2, (1320.0, 860.0));
    let sp2 = rt2.state.b.spaces[1].id;
    let sp2_name = rt2.state.b.space(sp2).unwrap().name.clone();
    rt2.state.open_tab("https://busy-a.example/");
    let tab_a = rt2.state.b.current().active.unwrap();
    rt2.state.open_tab("https://idle-b.example/");
    let tab_b = rt2.state.b.current().active.unwrap();
    rt2.frame(1.0 / 60.0);

    // Put tab_a behind a MoveBusy confirm and queue tab_b behind it
    rt2.state.confirm = Some(lointain::confirm::SpaceConfirm::MoveBusy {
        op: lointain::jars::MoveOp::Menu(tab_a, sp2),
        title: "Busy page".into(),
        dst: sp2_name,
        why: "typing".into(),
        others: 0,
    });
    rt2.state.queued_moves.push_back(lointain::jars::MoveOp::Menu(tab_b, sp2));

    // Trigger real Ctrl+Tab switcher from page focus (calls dismiss_confirm_quiet()):
    // 1) While switcher is held active, poll_pending_move must NOT interrupt it with a new modal.
    // 2) Once switcher closes (Escape), poll_pending_move must drain queued_moves so tab_b moves.
    r2.borrow_mut().deliver(Event::SwitcherStep { reverse: false });
    for _ in 0..15 {
        rt2.frame(0.02);
    }
    assert!(rt2.state.confirm.is_none(), "Ctrl+Tab switcher dismissed MoveBusy confirm");
    assert!(rt2.state.switcher.is_active(), "queued_moves must not interrupt an active Ctrl+Tab switcher");
    press(&mut rt2, Key::Escape);
    for _ in 0..4 {
        rt2.frame(1.0 / 60.0);
    }
    assert!(rt2.state.queued_moves.is_empty(), "poll_pending_move must drain queued_moves once switcher closes");
    // Answer AskBusy for tab_b if asked, and confirm tab_b moves to sp2
    let tab_b_req = {
        r2.borrow().sent.iter().rev().find_map(|c| match c {
            Command::AskBusy { tab: k, req } if *k == tab_b.0 => Some(*req),
            _ => None,
        })
    };
    if let Some(req) = tab_b_req {
        r2.borrow_mut().deliver(Event::Busy { tab: tab_b.0, req, busy: false });
        for _ in 0..4 {
            rt2.frame(1.0 / 60.0);
        }
    }
    assert_eq!(rt2.state.b.tab(tab_b).unwrap().space, sp2, "queued tab_b move must complete after Ctrl+Tab closes");
    assert_state_invariants(&rt2.state, "scenario_10 ctrl+tab queued_moves drained");

    // Verify another active confirmation (e.g. Archive) while queued_moves is non-empty does not spin idle frames
    let mut tx2 = Tx::default();
    let sp1 = rt2.state.b.spaces[0].id;
    assert!(rt2.state.open_archive_space_popup(sp1, None, &mut tx2));
    rt2.state.queued_moves.push_back(lointain::jars::MoveOp::Menu(tab_a, sp2));
    rt2.frame(1.0 / 60.0);
    let r_before = redraws();
    for _ in 0..10 {
        rt2.frame(1.0 / 60.0);
    }
    assert_eq!(redraws(), r_before, "idle frames with an unrelated confirm + queued_moves must not spin redraws");

    // Verify pressing Cmd+T and typing while a queued move is pending does NOT hijack the Command Bar
    rt2.state.dismiss_confirm_quiet();
    send_key(&mut rt2, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    type_text(&mut rt2, "git");
    for _ in 0..5 {
        rt2.frame(1.0 / 60.0);
    }
    assert!(rt2.state.bar.open, "queued_moves must not close or hijack an open Command Bar");
    assert_eq!(rt2.state.bar.query.text, "git", "typed Command Bar query must remain intact");
    assert!(rt2.state.confirm.is_none(), "MoveBusy must not pop over an open Command Bar");
    press(&mut rt2, Key::Escape);
    for _ in 0..4 {
        rt2.frame(1.0 / 60.0);
    }
    assert!(rt2.state.queued_moves.is_empty(), "queued_moves must drain once Command Bar closes");
    assert_state_invariants(&rt2.state, "scenario_10 cmd+t bar not hijacked");
}

/// Scenario 11: Split View stress — rapid flip, close active half, and narrow viewport resize.
#[test]
fn scenario_11_split_view_flip_close_and_narrow_resize() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let sp = rt.state.b.active_space;
    let t1 = rt.state.b.new_tab(sp, "https://left.example/").unwrap();
    let t2 = rt.state.b.new_tab(sp, "https://right.example/").unwrap();
    let _ = rt.state.b.select_tab(t1);
    rt.state.b.split(t1, t2, Side::Right).expect("split created");
    rt.frame(1.0 / 60.0);

    // Rapidly flip split 20 times via real Opt+Cmd+\ shortcut
    for i in 0..20 {
        send_key(&mut rt, Key::Command('\\'), Mods { cmd: true, alt: true, ..Mods::default() });
        assert_state_invariants(&rt.state, &format!("split flip {i}"));
    }

    // Open Find in split view, close active half via Cmd+W -> split must dissolve cleanly
    send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() });
    send_key(&mut rt, Key::Command('w'), Mods { cmd: true, ..Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.current().splits.is_empty(), "closing one split half must dissolve the split");
    assert_state_invariants(&rt.state, "scenario_11 after close");

    // Recreate split with live engine at minimum window size (720x480) -> both split panes must get real positive rects
    let (mut ns, _nr, _ng) = replay_state();
    ns.sidebar = false;
    let mut narrow = runtime_for(ns, (720.0, 480.0));
    narrow.state.open_tab("https://narrow-a.example/");
    let a = narrow.state.b.current().active.unwrap();
    narrow.state.open_tab("https://narrow-b.example/");
    let b = narrow.state.b.current().active.unwrap();
    narrow.state.b.split(a, b, Side::Right).expect("split created");
    narrow.frame(1.0 / 60.0);
    let (primary, left_rect, secondary) = lointain::split::place(&narrow.state, [0.0, 0.0, 720.0, 480.0]);
    let (_, right_rect) = secondary.expect("split must place a second pane at 720x480");
    assert!(primary.is_some());
    assert!(left_rect[2] >= 200.0 && right_rect[2] >= 200.0, "both split panes must have positive usable widths: left={left_rect:?}, right={right_rect:?}");
    assert!(
        (left_rect[0] + left_rect[2] <= right_rect[0] + 1.0) || (right_rect[0] + right_rect[2] <= left_rect[0] + 1.0),
        "split panes must not overlap: left={left_rect:?}, right={right_rect:?}"
    );
    assert_state_invariants(&narrow.state, "scenario_11 min window");
}

/// Scenario 12: Two-finger Space swipe colliding with multi-tab selection and coasting momentum.
#[test]
fn scenario_12_space_swipe_and_multiselection_collision() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    // Ensure at least 3 spaces exist
    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, ..Mods::default() });
    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, ..Mods::default() });
    let first_sp = rt.state.b.spaces[0].id;
    while rt.state.b.active_space != first_sp {
        send_key(&mut rt, Key::Left, Mods { cmd: true, alt: true, ..Mods::default() });
    }
    rt.frame(1.0 / 60.0);

    // Multi-select a regular tab row in Space 0 via real Cmd-click (must find & select it!)
    let t = rt.state.b.current().tabs[0];
    let r = rect_of(&rt, &format!("tab-{}", t.0)).expect("regular tab row must be visible in sidebar");
    rt.physical_input(PhysicalInput::Modifiers(Mods { cmd: true, ..Mods::default() }));
    rt.frame(0.0);
    click_point(&mut rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.physical_input(PhysicalInput::Modifiers(Mods::default()));
    rt.frame(0.0);
    assert!(rt.state.is_tab_selected(t), "Cmd-click must select the tab row");

    // Fire a sideways trackpad swipe over the sidebar followed immediately by momentum coasting
    let swipe_events = [
        WheelEvent::new(-40.0, 0.0).at(120.0, 300.0).precise(true).phase(GesturePhase::Began),
        WheelEvent::new(-120.0, 0.0).at(120.0, 300.0).precise(true).phase(GesturePhase::Moved),
        WheelEvent::new(-10.0, 0.0).at(120.0, 300.0).precise(true).phase(GesturePhase::Ended),
        // Late momentum coasting must NOT trigger a second Space switch
        WheelEvent::new(-100.0, 0.0).at(120.0, 300.0).precise(true).momentum(true).phase(GesturePhase::Moved),
        WheelEvent::new(-100.0, 0.0).at(120.0, 300.0).precise(true).momentum(true).phase(GesturePhase::Ended),
    ];
    for ev in swipe_events {
        rt.wheel_event(ev);
        rt.frame(1.0 / 60.0);
    }
    // Must advance to spaces[1] (proving swipe worked) and NEVER skip to spaces[2]
    assert_eq!(
        rt.state.b.active_space,
        rt.state.b.spaces[1].id,
        "one trackpad swipe with coasting must advance exactly one Space (to spaces[1])"
    );
    assert_state_invariants(&rt.state, "scenario_12");
}

/// Scenario 13: `Ctrl+Tab` switcher when target tab closes mid-switch or Escape cancels.
#[test]
fn scenario_13_ctrl_tab_switcher_tab_close_and_cancel() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let sp = rt.state.b.active_space;
    let t1 = rt.state.b.new_tab(sp, "https://one.example/").unwrap();
    let t2 = rt.state.b.new_tab(sp, "https://two.example/").unwrap();
    let _ = rt.state.b.select_tab(t1);
    rt.frame(1.0 / 60.0);

    // Trigger Ctrl+Tab and hold past HOLD_DELAY_SECS so switcher becomes visible
    send_key(&mut rt, Key::Tab, Mods { ctrl: true, ..Mods::default() });
    for _ in 0..15 {
        rt.frame(0.02);
    }
    assert!(rt.state.switcher.is_active(), "Ctrl+Tab must activate switcher");

    // Background tab t2 closes itself while switcher is active!
    rt.state.close(t2);
    rt.frame(1.0 / 60.0);
    assert_state_invariants(&rt.state, "scenario_13 after close during switch");

    // Pressing Escape must always dismiss switcher without panic
    press(&mut rt, Key::Escape);
    assert!(!rt.state.switcher.is_active(), "Escape must cancel switcher");
    assert_state_invariants(&rt.state, "scenario_13 end");
}

/// Scenario 14: Sleeping tabs race — busy tab with dirty form must not sleep, and closing a tab
/// while `AskBusy` is in flight must not panic when `Event::Busy` arrives late.
#[test]
fn scenario_14_sleeping_tabs_busy_and_late_reply_race() {
    let (mut s, replay, _guard) = replay_state();
    s.config.tabs.sleep_after = 1; // 1 minute
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let mut tx = Tx::default();

    rt.state.open_tab("https://form.example/draft");
    let form_tab = rt.state.b.current().active.unwrap();
    rt.state.on_engine(
        Event::Loading { tab: form_tab.0, loading: false, back: false, forward: false, secure: true },
        &mut tx,
    );
    rt.state.open_tab("https://idle.example/article");
    let idle_tab = rt.state.b.current().active.unwrap();
    rt.state.on_engine(
        Event::Loading { tab: idle_tab.0, loading: false, back: false, forward: false, secure: true },
        &mut tx,
    );
    rt.state.open_tab("https://other.example/");
    let _other_tab = rt.state.b.current().active.unwrap();
    rt.frame(1.0 / 60.0);

    // Advance clock past 1 minute so sleep::poll sends AskBusy for both background tabs
    for _ in 0..5 {
        rt.frame(20.0);
    }
    let ask_req_for = |t: lointain_core::TabId| {
        replay.borrow().sent.iter().rev().find_map(|c| match c {
            Command::AskBusy { tab, req } if *tab == t.0 => Some(*req),
            _ => None,
        })
    };
    let form_req = ask_req_for(form_tab).expect("sleep::poll must send AskBusy for form_tab");
    let idle_req = ask_req_for(idle_tab).expect("sleep::poll must send AskBusy for idle_tab");

    // Deliver answers through the real Replay -> poll loop (with real Rune clock)
    replay.borrow_mut().deliver(Event::Busy { tab: form_tab.0, req: form_req, busy: true });
    replay.borrow_mut().deliver(Event::Busy { tab: idle_tab.0, req: idle_req, busy: false });
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    // Advance past SNAPSHOT_WAIT_SECS (2.0 s) so idle_tab finishes putting its page to sleep
    rt.frame(3.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(!rt.state.created.contains(&idle_tab), "idle non-busy tab must actually sleep (proves test can fail)");
    assert!(rt.state.created.contains(&form_tab), "busy tab must remain awake");

    // Now close form_tab and deliver a stale late Busy(false) reply -> must be a safe no-op
    rt.state.close(form_tab);
    replay.borrow_mut().deliver(Event::Busy { tab: form_tab.0, req: form_req, busy: false });
    rt.frame(1.0 / 60.0);
    assert_state_invariants(&rt.state, "scenario_14");
}

/// Scenario 15: Renderer crash & load-error recovery + Reload + Zoom + Space switch.
#[test]
fn scenario_15_crash_recovery_reload_and_zoom_reentrancy() {
    let (s, replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let mut tx = Tx::default();

    rt.state.open_tab("https://unstable.example/app");
    let tab = rt.state.b.current().active.unwrap();
    rt.frame(1.0 / 60.0);

    // Deliver load failure, then renderer crash
    rt.state.on_engine(
        Event::LoadFailed(tab.0, "https://unstable.example/app".into()),
        &mut tx,
    );
    rt.frame(1.0 / 60.0);
    assert!(rt.state.is_recovery_tab(tab), "LoadFailed must show recovery state");

    rt.state.on_engine(Event::Crashed(tab.0), &mut tx);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.is_recovery_tab(tab), "Crashed must stay in recovery state");

    // Adjust zoom and trigger Reload (Cmd+R) repeatedly -> must emit both Zoom and Reload/Retry commands
    let sent_before_reload = replay.borrow().sent.len();
    send_key(&mut rt, Key::Command('='), Mods { cmd: true, ..Mods::default() });
    send_key(&mut rt, Key::Command('r'), Mods { cmd: true, ..Mods::default() });
    send_key(&mut rt, Key::Command('r'), Mods { cmd: true, ..Mods::default() });
    rt.frame(1.0 / 60.0);
    {
        let cmds = &replay.borrow().sent[sent_before_reload..];
        assert!(
            cmds.iter().any(|c| matches!(c, Command::Zoom { tab: k, .. } if *k == tab.0)),
            "Cmd+= must emit Command::Zoom, got: {cmds:?}"
        );
        assert!(
            cmds.iter()
                .any(|c| matches!(c, Command::Reload(k) | Command::Navigate { tab: k, .. } | Command::CreateTab { tab: k, .. } if *k == tab.0)),
            "Cmd+R on recovery tab must trigger a reload/retry command"
        );
    }

    // Subsequent successful navigation clears recovery
    rt.state.on_engine(Event::Url(tab.0, "https://stable.example/".into()), &mut tx);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.is_recovery_tab(tab), "navigating to new URL must clear recovery");
    assert!(!replay.borrow().sent.is_empty());
    assert_state_invariants(&rt.state, "scenario_15");
}

// =================================================================================================
// IV. Input, Persistence & Edge-Case UI Abuse (#16 - #20)
// =================================================================================================

/// Scenario 16: Command Bar & URL parser fuzzing (huge UTF-8 paste, control chars, PDF fragments,
/// rapid Cmd+T / Cmd+W / Shift+Cmd+T spam).
#[test]
fn scenario_16_command_bar_and_url_parser_fuzzing() {
    // Huge multi-byte UTF-8 + control chars must not panic `interpret`, `display`, or `host_str`
    let huge = format!("https://example.com/{}", "🦀é\u{0301}/\0\r\n".repeat(4000));
    let _ = core_url::interpret(&huge);
    let _ = core_url::host_str(&huge);
    let _ = core_url::display(&huge);

    // PDF fragment handling must never duplicate `#navpanes=0`
    let pdf1 = core_url::with_pdf_navpanes_hidden("https://example.com/A.PDF");
    assert_eq!(pdf1, "https://example.com/A.PDF#navpanes=0");
    let pdf2 = core_url::with_pdf_navpanes_hidden(&pdf1);
    assert_eq!(pdf2, pdf1, "with_pdf_navpanes_hidden must be idempotent");
    assert_eq!(core_url::strip_pdf_navpanes(&pdf2), "https://example.com/A.PDF");

    // Rapid Cmd+T / type / Esc / Cmd+W / Shift+Cmd+T spam in headless runtime
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    for i in 0..25 {
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        type_text(&mut rt, "example.com");
        press(&mut rt, Key::Escape);
        send_key(&mut rt, Key::Command('w'), Mods { cmd: true, ..Mods::default() });
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, shift: true, ..Mods::default() });
        assert_state_invariants(&rt.state, &format!("scenario_16 spam {i}"));
    }
}

/// Scenario 17: Bookmark import malformed/deeply-nested HTML & `javascript:` XSS filtering.
#[test]
fn scenario_17_bookmark_import_malformed_and_xss_filtering() {
    // 500-level deeply nested Netscape HTML must not stack-overflow
    let mut deep = String::from("<!DOCTYPE NETSCAPE-Bookmark-file-1>\n");
    for i in 0..500 {
        deep.push_str(&format!("<DT><H3>Folder {i}</H3><DL><p>\n"));
    }
    deep.push_str("<DT><A HREF=\"https://safe.example/deep\">Safe</A>\n");
    deep.push_str("<DT><A HREF=\"javascript:alert(1)\">XSS</A>\n");
    deep.push_str("<DT><A HREF=\"file:///etc/passwd\">Local</A>\n");
    deep.push_str("<DT><A HREF=\"lointain://settings\">Internal</A>\n");
    for _ in 0..500 {
        deep.push_str("</DL><p>\n");
    }

    let raw = core_bm::parse_bookmarks_file_str("bookmarks.html", &deep).expect("deep HTML parses without stack overflow");
    let preview = core_bm::group_bookmarks(raw);
    assert_eq!(preview.total_links(), 1, "only https://safe.example/deep should survive import filter");
    assert_eq!(preview.folders[0].bookmarks[0].url, "https://safe.example/deep");

    // Binary/garbage file must return Err, never panic
    assert!(core_bm::parse_bookmarks_file_str("corrupt.json", "{not valid json\0\u{FFFF}").is_err());

    // Applying import into a Private Space must be refused
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, shift: true, ..Mods::default() });
    let priv_sp = rt.state.b.active_space;
    let err = core_bm::apply_bookmark_import(&mut rt.state.b, priv_sp, "test", &preview);
    assert_eq!(err, Err(core_bm::BookmarkImportError::PrivateSpace));
    assert_state_invariants(&rt.state, "scenario_17");
}

/// Scenario 18: Live `config.toml` & `keys.toml` malformed/conflicting reload stress.
#[test]
fn scenario_18_live_config_and_keys_reload_resilience() {
    // Malformed TOML must fail cleanly with Err, never panic
    assert!(Config::parse("[[[broken toml\n[tabs]\nsleep_after = \"nan\"").is_err());
    assert!(Keymap::parse("not = [valid", &["bar.open"]).is_err());

    // Empty / unbound chords and conflicting chords must parse without panic
    let km = Keymap::parse(
        "\"bar.open\" = \"\"\n\"tab.close\" = [\"cmd+t\", \"cmd+w\"]\n",
        &["bar.open", "tab.close", "app.quit"],
    )
    .expect("valid override keymap");
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    rt.state.set_keymap(km);
    // Verify custom keymap took effect: Cmd+T now closes the active tab instead of opening bar
    let tabs_before = rt.state.b.tabs.len();
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(!rt.state.bar.open, "unbound bar.open must not open Command Bar on Cmd+T");
    assert_eq!(rt.state.b.tabs.len(), tabs_before - 1, "rebound tab.close on Cmd+T must close the active tab");
    // Open Settings while applying keymap updates
    send_key(&mut rt, Key::Command(','), Mods { cmd: true, ..Mods::default() });
    rt.frame(1.0 / 60.0);
    assert_state_invariants(&rt.state, "scenario_18");
}

/// Scenario 19: Sidebar Peek, Hover Preview & Copy Hint dismiss cleanly on Sidebar toggle / resize.
#[test]
fn scenario_19_sidebar_peek_hover_and_copy_hint_trap() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    // Hide sidebar (Cmd+S)
    send_key(&mut rt, Key::Command('s'), Mods { cmd: true, ..Mods::default() });
    assert!(!rt.state.sidebar, "Cmd+S hides sidebar");

    // Move pointer to left edge to trigger peek, then straight out / toggle sidebar / resize
    rt.pointer_move(2.0, 200.0);
    rt.frame(0.1);
    rt.pointer_move(1000.0, 400.0);
    rt.frame(0.5);

    // Toggle sidebar back on -> peek, hover preview, and copy hint must never stay trapped
    send_key(&mut rt, Key::Command('s'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.sidebar);
    assert!(!rt.state.peek.is_visible(), "restoring sidebar must hide peek drawer");
    assert!(!rt.state.hover_preview.is_visible(), "hover preview must not stay trapped");
    assert!(!rt.state.copy_hint.is_visible(), "copy hint must not stay trapped");
    rt.frame(1.0 / 60.0);
    assert_state_invariants(&rt.state, "scenario_19");
}

/// Scenario 20: Kept folders, 12+ pinned tiles, 15+ Spaces overflow & pin/unpin inside split.
#[test]
fn scenario_20_folders_pins_and_spaces_overflow_stress() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));

    // Create 15 extra Spaces via real Cmd+N shortcut so the Spaces footer overflows
    for _ in 0..15 {
        send_key(&mut rt, Key::Command('n'), Mods { cmd: true, ..Mods::default() });
    }
    assert!(rt.state.b.spaces.len() >= 16, "15+ spaces created via Cmd+N");
    let sp = rt.state.b.active_space;

    // Create a split and attempt PinTab on one of its tabs -> must preserve split invariants cleanly,
    // and pinning a regular tab in the same space must succeed.
    let a = rt.state.b.new_tab(sp, "https://split-a.example/").unwrap();
    let b = rt.state.b.new_tab(sp, "https://split-b.example/").unwrap();
    let c = rt.state.b.new_tab(sp, "https://regular-pin.example/").unwrap();
    let _ = rt.state.b.select_tab(a);
    let _ = rt.state.b.split(a, b, Side::Right);
    let mut tx = Tx::default();
    rt.state.run(Action::PinTab, &mut tx);
    rt.frame(1.0 / 60.0);
    assert_state_invariants(&rt.state, "scenario_20 after pin in split");
    let _ = rt.state.b.select_tab(c);
    rt.state.run(Action::PinTab, &mut tx);
    assert!(rt.state.b.space(sp).unwrap().pinned.contains(&c), "PinTab must pin a regular tab");

    // Pin 14 more tabs and verify 15+ pinned tiles are retained without layout panic
    for i in 0..14 {
        let id = rt.state.b.new_tab(sp, &format!("https://pin{i}.example/")).unwrap();
        let _ = rt.state.b.pin(id);
    }
    assert!(
        rt.state.b.space(sp).unwrap().pinned.len() >= 15,
        "15+ pinned tiles must all be retained in the Space"
    );
    let long_folder = "📁 ".repeat(60);
    let fid = rt.state.b.create_folder(sp, &long_folder, Section::Kept, &[]).expect("folder created");
    let stored_name = &rt.state.b.space(sp).unwrap().folder(fid).unwrap().name;
    assert!(
        stored_name.chars().count() <= lointain_core::model::MAX_FOLDER_NAME,
        "folder name must be capped to MAX_FOLDER_NAME, got {} chars",
        stored_name.chars().count()
    );

    // Render full frame with overflowed spaces + maxed pins + long folder name
    rt.frame(1.0 / 60.0);
    assert_state_invariants(&rt.state, "scenario_20 end");
}

// =================================================================================================
// Stretch: Deterministic Seeded Cross-Feature Fuzzing (500 steps)
// =================================================================================================

#[test]
fn stretch_seeded_cross_feature_fuzz_500_steps() {
    let (mut s, replay, _guard) = replay_state();
    s.config.tabs.sleep_after = 1; // 1 minute so sleeping tabs actually trigger during fuzzing
    let mut rt = runtime_for(s, (1320.0, 860.0));
    let mut tx = Tx::default();
    let mut seed: u64 = 0xC0FFEE_100F_A55E;
    let mut next = || -> u64 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    let mut splits_seen = 0usize;
    let mut tabs_slept = 0usize;
    let mut recent_ops: VecDeque<(usize, u64)> = VecDeque::with_capacity(10);

    for step in 0..500 {
        let created_before = rt.state.created.len();
        let op = next() % 18;
        if recent_ops.len() == 10 {
            recent_ops.pop_front();
        }
        recent_ops.push_back((step, op));
        match op {
            0 => send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() }),
            1 => send_key(&mut rt, Key::Command('l'), Mods { cmd: true, ..Mods::default() }),
            2 => send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() }),
            3 => send_key(&mut rt, Key::Command('w'), Mods { cmd: true, ..Mods::default() }),
            4 => send_key(&mut rt, Key::Command('t'), Mods { cmd: true, shift: true, ..Mods::default() }),
            5 => send_key(&mut rt, Key::Command('s'), Mods { cmd: true, ..Mods::default() }),
            6 => press(&mut rt, Key::Escape),
            7 => {
                if rt.state.b.spaces.len() < 6 {
                    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, ..Mods::default() });
                } else {
                    send_key(&mut rt, Key::Right, Mods { cmd: true, alt: true, ..Mods::default() });
                }
            }
            8 => {
                if rt.state.b.in_private() {
                    rt.state.end_private();
                } else {
                    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, shift: true, ..Mods::default() });
                }
            }
            9 => {
                if let Some(active) = rt.state.b.current().active {
                    let priv_now = rt.state.b.in_private();
                    rt.state.on_engine(
                        Event::LinkPreview { from: active.0, url: "https://fuzz.example/item".into(), private: priv_now },
                        &mut tx,
                    );
                }
            }
            10 => {
                let _ = rt.state.promote_link_preview(&mut tx);
            }
            11 => {
                let _ = rt.state.dismiss_link_preview(&mut tx);
            }
            12 => {
                let sp = rt.state.b.active_space;
                if !rt.state.b.in_private() {
                    rt.state.open_archive_space_popup(sp, None, &mut tx);
                }
            }
            13 => {
                send_key(&mut rt, Key::Tab, Mods { ctrl: true, ..Mods::default() });
            }
            14 => {
                let url = if rt.state.b.in_private() {
                    format!("https://fuzz-priv-{step}.example/")
                } else {
                    format!("https://fuzz-{step}.example/")
                };
                rt.state.open_tab(&url);
                if let Some(t) = rt.state.b.current().active {
                    replay.borrow_mut().deliver(Event::Loading {
                        tab: t.0,
                        loading: false,
                        back: false,
                        forward: false,
                        secure: true,
                    });
                }
            }
            15 => {
                // Create a split via real Opt+Cmd+T (split.new_tab) or pair two tabs in space
                send_key(&mut rt, Key::Command('t'), Mods { cmd: true, alt: true, ..Mods::default() });
                if rt.state.b.current().splits.is_empty() {
                    let sp = rt.state.b.active_space;
                    let tabs: Vec<_> = rt.state.b.current().tabs.iter().copied().take(2).collect();
                    if tabs.len() == 2 {
                        let _ = rt.state.b.split(tabs[0], tabs[1], Side::Right);
                    }
                    let _ = sp;
                }
            }
            16 => {
                // Advance clock by 45s and answer any AskBusy questions so idle tabs actually sleep
                rt.frame(45.0);
                let asks: Vec<(u64, u64)> = replay
                    .borrow()
                    .sent
                    .iter()
                    .rev()
                    .take(8)
                    .filter_map(|c| match c {
                        Command::AskBusy { tab, req } => Some((*tab, *req)),
                        _ => None,
                    })
                    .collect();
                for (tab, req) in asks {
                    replay.borrow_mut().deliver(Event::Busy { tab, req, busy: false });
                }
                rt.frame(3.0);
            }
            _ => {
                send_key(&mut rt, Key::Command('\\'), Mods { cmd: true, alt: true, ..Mods::default() });
            }
        }
        rt.frame(1.0 / 60.0);
        if !rt.state.b.current().splits.is_empty() {
            splits_seen += 1;
        }
        if op == 16 && rt.state.created.len() < created_before && !rt.state.b.in_private() {
            tabs_slept += created_before - rt.state.created.len();
        }
        assert!(
            !rt.state.history.iter().any(|h| h.url.contains("fuzz-priv-")),
            "fuzz step {step} (recent={recent_ops:?}): private URL leaked into persistent history"
        );
        assert_state_invariants(&rt.state, &format!("fuzz step {step} (recent={recent_ops:?})"));
    }
    assert!(splits_seen > 0, "fuzz must actually exercise Split View (got 0 steps with splits)");
    assert!(tabs_slept > 0, "fuzz must actually exercise sleeping tabs (got 0 tabs slept)");
}

// =================================================================================================
// V. New High-Risk Security & Isolation Scenarios (#21 - #23)
// =================================================================================================

/// Scenario 21: Agent Run Token isolation — an agent run token must never reach a user-dragged
/// tab in the same folder, another folder, Private Night, or non-web URLs, and loses all access
/// once altered or ended.
#[test]
fn scenario_21_agent_run_token_isolation() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let sp = rt.state.b.active_space;
    let agent_folder = rt.state.b.create_agent_folder(sp, "Agent Work", "claude").unwrap();
    let other_folder = rt.state.b.create_folder(sp, "Personal", Section::Kept, &[]).unwrap();

    // Start an agent run with a 32-byte secret
    let mut runs = AgentRuns::default();
    let secret = [0xA5u8; 32];
    let token = runs.start(agent_folder, &secret);
    assert!(runs.folder(&token, &rt.state.b) == Some(agent_folder));

    // Tab opened BY the agent is reachable; tab opened by the person and placed into the same
    // folder is NOT reachable by the agent token.
    let agent_tab = rt.state.b.new_tab_in_folder(sp, agent_folder, "https://docs.rs/").unwrap();
    runs.opened(agent_folder, agent_tab);
    let user_tab = rt.state.b.new_tab_in_folder(sp, agent_folder, "https://bank.example/").unwrap();
    let other_tab = rt.state.b.new_tab_in_folder(sp, other_folder, "https://mail.example/").unwrap();

    assert!(runs.reaches_tab(&token, agent_tab, &rt.state.b), "agent token must reach its own tab");
    assert!(!runs.reaches_tab(&token, user_tab, &rt.state.b), "agent token must NEVER reach a person's tab in the same folder");
    assert!(!runs.reaches_tab(&token, other_tab, &rt.state.b), "agent token must NEVER reach another folder's tab");

    // Agent run must refuse non-web schemes
    assert!(agent_run::may_visit("https://example.com/"));
    assert!(!agent_run::may_visit("file:///etc/passwd"));
    assert!(!agent_run::may_visit("lointain://settings"));
    assert!(!agent_run::may_visit("chrome://extensions"));
    assert!(!agent_run::may_visit("javascript:alert(1)"));

    // Altered token or ended run reaches nothing
    let mut bad_token = token.clone();
    bad_token.push('0');
    assert_eq!(runs.folder(&bad_token, &rt.state.b), None);
    assert!(!runs.reaches_tab(&bad_token, agent_tab, &rt.state.b));
    runs.end(agent_folder);
    assert_eq!(runs.folder(&token, &rt.state.b), None);
    assert!(!runs.reaches_tab(&token, agent_tab, &rt.state.b));
}

/// Scenario 22: Luau Mods (`mods.rs`) sandbox escape, infinite loop DoS, and tab-bomb DoS.
#[test]
fn scenario_22_luau_mods_sandbox_and_tab_bomb_dos() {
    let dir = std::env::temp_dir().join(format!(
        "lointain-break-mods-{}",
        std::thread::current().name().unwrap_or("test").replace("::", "-")
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _guard = TempDirGuard(dir.clone());

    // 1. Sandbox escape attempts (os.execute / io.open)
    std::fs::write(
        dir.join("escape.luau"),
        r#"lointain.command({ id = "esc", title = "Escape" }, function() os.execute("id") end)"#,
    )
    .unwrap();
    // 2. Infinite loop DoS
    std::fs::write(
        dir.join("hang.luau"),
        r#"lointain.command({ id = "hang", title = "Hang" }, function() while true do end end)"#,
    )
    .unwrap();
    // 3. Tab-bomb DoS (5,000 lointain.open calls in 1 run -> must be capped at MAX_EFFECTS)
    std::fs::write(
        dir.join("tabbomb.luau"),
        r#"lointain.command({ id = "bomb", title = "Bomb" }, function() for i = 1, 5000 do lointain.open("https://example.com/" .. i) end end)"#,
    )
    .unwrap();
    // 4. Syntax error mod -> must be recorded in problems, not panic
    std::fs::write(dir.join("broken.luau"), "function ((( broken").unwrap();

    let mods = lointain::mods::Mods::load(&dir);
    assert!(mods.problems.iter().any(|p| p.contains("broken.luau")), "broken mod must be reported in problems");

    assert!(mods.run("escape:esc", lointain::mods::Snapshot::default()).is_err(), "os.execute must fail in sandbox");
    let hang_err = mods.run("hang:hang", lointain::mods::Snapshot::default()).unwrap_err();
    assert!(hang_err.contains("250 ms"), "infinite loop must be interrupted at 250 ms, got: {hang_err}");

    let bomb_err = mods.run("tabbomb:bomb", lointain::mods::Snapshot::default()).unwrap_err();
    assert!(
        bomb_err.contains(&lointain::mods::MAX_EFFECTS.to_string()),
        "5000-tab bomb must be stopped by MAX_EFFECTS cap, got: {bomb_err}"
    );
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

// =================================================================================================
// VI. Named Bug-Regression Tests (each failed before its fix in this run)
// =================================================================================================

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

#[test]
fn bug_03_luau_mod_tab_bomb_capped_at_max_effects() {
    let dir = std::env::temp_dir().join("lointain-break-bug03-tabbomb");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _guard = TempDirGuard(dir.clone());
    std::fs::write(
        dir.join("bomb.luau"),
        r#"lointain.command({ id = "go", title = "Go" }, function() for i = 1, 100 do lointain.open("https://example.com/" .. i) end end)"#,
    )
    .unwrap();
    let mods = lointain::mods::Mods::load(&dir);
    assert!(mods.run("bomb:go", lointain::mods::Snapshot::default()).is_err());
}
