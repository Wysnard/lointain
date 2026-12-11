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

    // Set and clear space color
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "#4488cc".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().color.as_deref(), Some("#4488cc"));
    let (resp, _) = ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::SpaceColor { color: "none".into() });
    assert!(resp.ok);
    assert_eq!(rt.state.b.current().color, None);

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
