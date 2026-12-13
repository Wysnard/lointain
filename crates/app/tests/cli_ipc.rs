//! Tests for the `lointain` CLI: live IPC handlers against `State` + `Replay`, config/theme/
//! extensions/mods/install-cli subprocesses, and Unix socket IPC round-trips.

use std::path::PathBuf;
use std::process::Command;

use lointain::ipc;
use lointain::state::State;
use lointain_core::Browser;
use lointain_core::cli::{IpcRequest, SpaceInfo, StatusInfo, TabInfo};
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_engine::seam::Replay;
use rune::{App, Env, Runtime};

fn make_app() -> Runtime<State> {
    let (engine, _replay) = Replay::shared(vec![]);
    let dir = std::env::temp_dir().join(format!("lointain-cli-ipc-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(
        dir,
        Config::default(),
        Theme::default_theme(),
        Browser::first_run(&Config::default().spaces),
        vec![],
        Default::default(),
        engine,
    );
    s.set_keymap(Default::default());
    s.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lointain-cli-home-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn lointain_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_lointain"))
}

#[test]
fn live_ipc_handlers_control_tabs_spaces_actions_and_color() {
    let mut rt = make_app();
    let mut tx = rune::Tx::default();

    // Status
    let (resp, changed) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Status);
    assert!(resp.ok && !changed);
    let st: StatusInfo = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert!(st.running);
    assert_eq!(st.active_space.as_deref(), Some("Personal"));
    assert_eq!(st.spaces, 2);

    // Open a tab (bare host resolves to https://)
    let (resp, changed) = ipc::handle_sync_request(
        &mut rt.state,
        &mut tx,
        IpcRequest::Open { url: "example.com".into(), space: None, private: false, background: false },
    );
    assert!(resp.ok && changed);
    let t1: TabInfo = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert_eq!(t1.url, "https://example.com");
    assert!(t1.active);

    // Open a second tab in background
    let (resp, _) = ipc::handle_sync_request(
        &mut rt.state,
        &mut tx,
        IpcRequest::Open { url: "https://rust-lang.org/".into(), space: None, private: false, background: true },
    );
    assert!(resp.ok);
    let t2: TabInfo = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert!(!t2.active, "background open keeps prior tab active");

    // List tabs
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Tabs { space: None, all: false });
    let tabs: Vec<TabInfo> = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert_eq!(tabs.len(), 2);

    // Focus tab 2
    let (resp, changed) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Focus { tab: t2.id });
    assert!(resp.ok && changed);
    assert_eq!(rt.state.b.current().active.map(|id| id.0), Some(t2.id));

    // Create, switch, and delete space
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceNew { name: "Research".into() });
    assert!(resp.ok);
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceSwitch { target: "Research".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().name, "Research");

    // Set and clear space color (hex, none preserving space hue, and named palette swatches including grey/blue)
    let research_hue = rt.state.b.current().hue;
    assert_eq!(research_hue, 2, "Research (3rd space) stays Green");
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "#4488cc".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().color.as_deref(), Some("#4488cc"));
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "none".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().color, None);
    assert_eq!(rt.state.b.current().hue, research_hue, "clearing custom color keeps the space's palette hue");
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "grey".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().hue, lointain_core::theme::DEFAULT_SPACE_HUE);
    assert_eq!(rt.state.b.current().color, None);
    assert_eq!(resp.data.as_ref().and_then(|d| d["palette"].as_str()), Some("Grey"));
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "blue".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().hue, 0);
    assert_eq!(rt.state.b.current().color, None);
    assert_eq!(resp.data.as_ref().and_then(|d| d["palette"].as_str()), Some("Blue"));
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "gray".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().hue, lointain_core::theme::DEFAULT_SPACE_HUE);
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "not-a-color".into() });
    assert!(!resp.ok);

    // Delete Research space
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceDelete { target: "Research".into() });
    assert!(resp.ok);

    // List spaces
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpacesList);
    let spaces: Vec<SpaceInfo> = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert_eq!(spaces.len(), 2);

    // Run built-in action
    let before = rt.state.sidebar;
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Action { id: "sidebar.toggle".into() });
    assert!(resp.ok);
    assert_ne!(rt.state.sidebar, before);

    // Unknown action fails cleanly
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Action { id: "no.such.action".into() });
    assert!(!resp.ok);

    // Close tab
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Close { tab: Some(t1.id) });
    assert!(resp.ok);
    assert!(rt.state.b.tab(lointain_core::TabId(t1.id)).is_none());
}

#[test]
fn cli_binary_config_theme_extensions_mods_and_install() {
    let home = temp_home("manage");
    let run = |args: &[&str]| {
        Command::new(lointain_bin())
            .env("LOINTAIN_HOME", &home)
            .args(args)
            .output()
            .expect("run lointain cli")
    };

    // --version --json
    let out = run(&["--json", "version"]);
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["name"], "lointain");

    // status when not running -> exit 1 + running: false
    let out = run(&["--json", "status"]);
    assert_eq!(out.status.code(), Some(1));
    let st: StatusInfo = serde_json::from_slice(&out.stdout).unwrap();
    assert!(!st.running);

    // bad command -> exit 2
    let out = run(&["not-a-command"]);
    assert_eq!(out.status.code(), Some(2));

    // action --list --json
    let out = run(&["--json", "action", "--list"]);
    assert!(out.status.success());
    let actions: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert!(actions.iter().any(|a| a["id"] == "sidebar.toggle"));

    // config set + get
    let out = run(&["config", "set", "transparency", "high"]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let out = run(&["--json", "config", "get", "transparency"]);
    assert!(out.status.success());
    let gv: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(gv["value"], "high");

    // theme scheme + show
    let out = run(&["theme", "scheme", "dark"]);
    assert!(out.status.success());
    let out = run(&["--json", "theme", "show"]);
    let tv: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(tv["transparency"], "high");
    assert_eq!(tv["pages_scheme"], "dark");

    // extensions add/list/remove
    let ext_dir = home.join("my-ext");
    std::fs::create_dir_all(&ext_dir).unwrap();
    std::fs::write(ext_dir.join("manifest.json"), r#"{"manifest_version":3,"name":"TestExt","version":"1.0"}"#).unwrap();
    let out = run(&["extensions", "add", ext_dir.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let out = run(&["--json", "extensions", "list"]);
    let el: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(el.len(), 1);
    assert_eq!(el[0]["valid"], true);
    let out = run(&["extensions", "remove", ext_dir.to_str().unwrap()]);
    assert!(out.status.success());

    // mods disable/enable/list
    let out = run(&["mods", "disable"]);
    assert!(out.status.success());
    let out = run(&["--json", "mods", "list"]);
    let ml: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(ml["enabled"], false);
    assert!(run(&["mods", "enable"]).status.success());

    // install-cli into temp dir
    let bin_dir = home.join("bin");
    let out = run(&["--json", "install-cli", bin_dir.to_str().unwrap()]);
    assert!(out.status.success());
    assert!(bin_dir.join("lointain").exists());

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn long_unix_socket_path_falls_back_consistently_and_round_trips() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;
    use std::time::Duration;

    // Short config dir stays in-place under its canonical directory (matching `/tmp` and `/private/tmp`).
    let short_base = PathBuf::from("/tmp");
    let canon_tmp = short_base.canonicalize().unwrap_or(short_base.clone());
    let short = short_base.join("ltn-short");
    assert_eq!(ipc::live_socket_path(&short), canon_tmp.join("ltn-short/lointain.sock"));
    assert_eq!(ipc::live_socket_path(&short), ipc::live_socket_path(&canon_tmp.join("ltn-short")));
    assert_eq!(ipc::session_socket_path(&short, "dev"), canon_tmp.join("ltn-short/sessions/dev.sock"));

    // Deep config dir whose preferred socket path exceeds macOS 104-byte SUN_LEN.
    let base = temp_home("long-sock");
    let deep = base
        .join("very-long-worktree-directory-segment-one")
        .join("very-long-worktree-directory-segment-two")
        .join("home-profile");
    assert!(
        deep.join("lointain.sock").as_os_str().as_bytes().len() > 104,
        "test fixture must exceed macOS sun_path limit"
    );

    // Deterministic before and after directory creation.
    let sock_before = ipc::live_socket_path(&deep);
    std::fs::create_dir_all(&deep).unwrap();
    let sock_after = ipc::live_socket_path(&deep);
    assert_eq!(sock_before, sock_after, "fallback socket path must be identical before and after dir creation");
    assert!(
        sock_after.as_os_str().as_bytes().len() <= ipc::MAX_UNIX_SOCKET_BYTES,
        "fallback live socket must fit SUN_LEN: {}",
        sock_after.display()
    );

    let other_deep = base
        .join("very-long-worktree-directory-segment-one")
        .join("very-long-worktree-directory-segment-two")
        .join("other-profile");
    assert_ne!(sock_after, ipc::live_socket_path(&other_deep), "distinct config dirs must get distinct sockets");

    let sess_sock = ipc::session_socket_path(&deep, "very-long-session-identifier-name");
    assert!(
        sess_sock.as_os_str().as_bytes().len() <= ipc::MAX_UNIX_SOCKET_BYTES,
        "fallback session socket must fit SUN_LEN: {}",
        sess_sock.display()
    );
    assert_ne!(sess_sock, sock_after);

    // Bind a real Unix socket at the fallback path and round-trip an IPC request + verify CLI sees the exact same path
    // EVEN when launched with a completely different TMPDIR!
    ipc::ensure_socket_parent(&sock_after).expect("safe socket parent");
    let _ = std::fs::remove_file(&sock_after);
    let listener = UnixListener::bind(&sock_after).expect("bind fallback Unix socket");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).expect("read");
        let req: IpcRequest = serde_json::from_str(line.trim()).expect("parse req");
        assert!(matches!(req, IpcRequest::Status));
        let resp = lointain_core::cli::IpcResponse::ok(serde_json::json!({ "ok_from_fallback": true }));
        let mut out = serde_json::to_string(&resp).unwrap();
        out.push('\n');
        stream.write_all(out.as_bytes()).unwrap();
    });

    let resp = ipc::send_request(&sock_after, &IpcRequest::Status, Duration::from_secs(3))
        .expect("IPC round-trip over fallback socket");
    assert!(resp.ok);
    assert_eq!(resp.data.unwrap()["ok_from_fallback"], true);
    server.join().unwrap();
    let _ = std::fs::remove_file(&sock_after);

    // CLI subprocesses with DIFFERENT TMPDIR values must compute the exact same fallback socket.
    let alt_tmp_a = temp_home("alt-tmp-a");
    let alt_tmp_b = temp_home("alt-tmp-b");
    for tmp in [&alt_tmp_a, &alt_tmp_b] {
        let out = Command::new(lointain_bin())
            .env("LOINTAIN_HOME", &deep)
            .env("TMPDIR", tmp)
            .args(["--json", "status"])
            .output()
            .expect("run lointain status");
        assert_eq!(out.status.code(), Some(1));
        let st: StatusInfo = serde_json::from_slice(&out.stdout).expect("parse status json");
        assert_eq!(
            PathBuf::from(&st.socket),
            sock_after,
            "fallback socket must be deterministic across different TMPDIR ({})",
            tmp.display()
        );
    }

    // Normal symlinked LOINTAIN_HOME: canonicalizes to real target, passes ensure_socket_parent,
    // and matches real target's socket path.
    let short_real = PathBuf::from(format!("/tmp/ltn-sym-real-{}", std::process::id()));
    let short_link = PathBuf::from(format!("/tmp/ltn-sym-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&short_real);
    let _ = std::fs::remove_file(&short_link);
    std::fs::create_dir_all(&short_real).unwrap();
    symlink(&short_real, &short_link).unwrap();

    let sock_from_real = ipc::live_socket_path(&short_real);
    let sock_from_link = ipc::live_socket_path(&short_link);
    assert_eq!(sock_from_link, sock_from_real, "symlinked profile must resolve to same socket as real dir");
    ipc::ensure_socket_parent(&sock_from_link).expect("canonicalized symlink profile must pass ensure_socket_parent");

    // Short symlink pointing to a LONG real profile must ALSO fall back identically to the long real profile.
    let short_link_to_long = PathBuf::from(format!("/tmp/ltn-sym-long-{}", std::process::id()));
    let _ = std::fs::remove_file(&short_link_to_long);
    symlink(&deep, &short_link_to_long).unwrap();
    assert_eq!(
        ipc::live_socket_path(&short_link_to_long),
        sock_after,
        "short symlink -> long profile must use the same fallback socket as the long target"
    );

    // LONG symlink pointing to a short real profile must resolve to the short real target.
    let long_link_to_short = base
        .join("very-long-worktree-directory-segment-one")
        .join("very-long-worktree-directory-segment-two")
        .join("symlink-to-short-profile");
    let _ = std::fs::remove_file(&long_link_to_short);
    symlink(&short_real, &long_link_to_short).unwrap();
    assert_eq!(
        ipc::live_socket_path(&long_link_to_short),
        sock_from_real,
        "long symlink -> short profile must resolve to the short real target"
    );

    // Direct symlink parent passed to ensure_socket_parent (e.g. attacker-planted symlinked dir)
    // MUST still be refused!
    let unsafe_dir_sock = short_link.join("lointain.sock");
    assert!(
        ipc::ensure_socket_parent(&unsafe_dir_sock).is_err(),
        "ensure_socket_parent must still refuse a raw symlink parent directory"
    );
    // Symlink at the socket path itself must also be refused.
    let raw_sym_sock = short_real.join("evil.sock");
    let _ = std::fs::remove_file(&raw_sym_sock);
    symlink("/tmp/nonexistent-target", &raw_sym_sock).unwrap();
    assert!(
        ipc::ensure_socket_parent(&raw_sym_sock).is_err(),
        "ensure_socket_parent must refuse a symlink at socket_path"
    );

    let _ = std::fs::remove_file(&raw_sym_sock);
    let _ = std::fs::remove_file(&short_link);
    let _ = std::fs::remove_file(&short_link_to_long);
    let _ = std::fs::remove_file(&long_link_to_short);
    let _ = std::fs::remove_dir_all(&short_real);
    let _ = std::fs::remove_dir_all(&alt_tmp_a);
    let _ = std::fs::remove_dir_all(&alt_tmp_b);
    let _ = std::fs::remove_dir_all(&base);
}
