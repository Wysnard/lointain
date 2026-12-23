//! The CLI's parse surface as a golden file: every subcommand, alias and flag, every error
//! message, and the page scripts, key combos and snapshot text it builds, so a change shows up
//! as a diff of `cli_parse.golden`.
//! Bless an intended change with `LOINTAIN_BLESS=1 cargo test -p lointain-core --test cli_parse`.

use lointain_core::cli::{
    HELP_OVERVIEW, ScrollDir, SnapshotNode, SnapshotResult, WaitSpec, decode_base64, focus_target_js,
    format_snapshot_human, is_cli_invocation, parse_args, parse_key_combo, resolve_target_js, scroll_js, snapshot_js,
    text_js, wait_condition_js,
};

const TABLE: &[&[&str]] = &[
    // Help, version and globals.
    &[],
    &["-h"],
    &["--help"],
    &["help", "config"],
    &["-V"],
    &["--version"],
    &["version"],
    &["--json", "status"],
    &["status", "--json"],
    &["--headless", "text", "https://example.com"],
    &["--session", "work", "snapshot"],
    &["--session"],
    &["--session", "../evil", "tabs"],
    &["--session", "", "tabs"],
    &["--session", "a-name_1", "tabs"],
    &["--tab", "7", "click", "@e1"],
    &["--tab"],
    &["--tab", "x", "status"],
    &["--timeout", "2.5", "status"],
    &["--timeout"],
    &["--timeout", "abc", "status"],
    &["--timeout", "0", "status"],
    &["--timeout", "-1", "status"],
    &["--timeout", "inf", "status"],
    &["--", "--json", "status"],
    &["eval", "--", "--json"],
    &["--headless-daemon"],
    &["--headless-daemon", "dev"],
    &["--headless-daemon", "bad/name"],
    &["unknown-cmd"],
    // Live browser control.
    &["open"],
    &["open", "example.com"],
    &["open", "example.com", "--space", "Work", "--private", "--background"],
    &["open", "example.com", "-s", "Work", "-p", "-b"],
    &["open", "example.com", "--space"],
    &["open", "a", "b"],
    &["open", "example.com", "--nope"],
    &["tabs"],
    &["tabs", "list", "--all"],
    &["tabs", "-a", "-s", "Work"],
    &["tabs", "--space"],
    &["tabs", "focus", "4"],
    &["tabs", "focus"],
    &["tabs", "focus", "x"],
    &["tabs", "close"],
    &["tabs", "close", "5"],
    &["tabs", "close", "x"],
    &["tabs", "bogus"],
    &["focus"],
    &["focus", "3"],
    &["focus", "x"],
    &["close"],
    &["close", "9"],
    &["close", "x"],
    &["--tab", "6", "close"],
    &["spaces"],
    &["space", "list"],
    &["spaces", "switch", "Work"],
    &["spaces", "use", "2"],
    &["spaces", "switch"],
    &["spaces", "new", "Research"],
    &["spaces", "create"],
    &["spaces", "delete", "Work"],
    &["spaces", "rm"],
    &["spaces", "jars"],
    &["spaces", "jars", "forget", "4"],
    &["spaces", "jars", "forget", "4", "--yes"],
    &["spaces", "jars", "forget", "x"],
    &["spaces", "bogus"],
    &["folders"],
    &["folders", "list", "--space", "Work"],
    &["folders", "new", "Flights", "--agent", "claude"],
    &["folders", "new", "Refs", "--kept"],
    &["folders", "new", "X", "--agent", "a", "--kept"],
    &["folders", "new"],
    &["folders", "open", "https://a.example", "--token", "t"],
    &["folders", "open"],
    &["folders", "tabs", "--token", "t"],
    &["folders", "done", "--token", "t"],
    &["folders", "stop", "--token", "t"],
    &["eval", "1", "--tab", "8", "--token"],
    &["eval", "1", "--tab", "8", "--token", "t"],
    &["eval", "1", "--token", "t"],
    &["wait", "200", "--token", "t"],
    &["status", "--token", "t"],
    &["config", "get", "search.url", "--token", "t"],
    &["folders", "keep", "Refs", "--token", "t"],
    &["--headless", "eval", "1", "--tab", "8", "--token", "t"],
    &["folders", "let-go", "Flights"],
    &["folders", "color", "7", "sand"],
    &["folders", "bogus"],
    &["folders", "archived"],
    &["folders", "restore", "#12"],
    &["folders", "forget", "12"],
    &["folders", "restore", "x"],
    &["action"],
    &["actions", "--list"],
    &["action", "-l"],
    &["action", "list"],
    &["action", "sidebar.toggle"],
    &["action", "sidebar.toggle", "extra"],
    // Page automation.
    &["goto"],
    &["goto", "example.com"],
    &["navigate", "example.com", "ignored"],
    &["snapshot"],
    &["snap", "https://example.com", "-i"],
    &["snapshot", "--interactive"],
    &["snapshot", "a", "b"],
    &["snapshot", "--bogus"],
    &["click"],
    &["click", "@e1"],
    &["type", "@e2", "hello", "world", "--clear", "--submit"],
    &["fill", "#q", "x"],
    &["type", "@e2"],
    &["type", "@e2", "x", "--bogus"],
    &["press"],
    &["press", "Enter"],
    &["key", "cmd+a"],
    &["scroll"],
    &["scroll", "up"],
    &["scroll", "top"],
    &["scroll", "bottom"],
    &["scroll", "left", "20"],
    &["scroll", "right"],
    &["scroll", "down", "300"],
    &["scroll", "-200"],
    &["scroll", "up", "50", "--selector", "#list"],
    &["scroll", "-s", ".pane"],
    &["scroll", "--selector"],
    &["scroll", "sideways"],
    &["eval"],
    &["eval", "document.title"],
    &["js", "--url", "https://example.com", "1+1"],
    &["eval", "--url"],
    &["eval", "a", "b"],
    &["text"],
    &["text", "https://example.com"],
    &["text", "about:blank", "main"],
    &["text", "file:///tmp/a.html"],
    &["text", "--selector", "h1", "--url", "https://example.com"],
    &["text", "-s", "h1"],
    &["text", "h1"],
    &["text", "h1", "h2"],
    &["text", "--selector"],
    &["text", "--url"],
    &["text", "--bogus"],
    &["screenshot"],
    &["shot", "https://example.com", "-o", "shot.png", "--full-page"],
    &["screenshot", "--out", "a.png", "--full"],
    &["screenshot", "--output", "a.png"],
    &["screenshot", "a.png"],
    &["screenshot", "https://example.com", "a.png"],
    &["screenshot", "a.png", "b.png"],
    &["screenshot", "-o"],
    &["screenshot", "--bogus"],
    &["wait"],
    &["wait", "--selector", "#done"],
    &["wait", "-s", "#done"],
    &["wait", "--selector"],
    &["wait", "--text", "Loaded"],
    &["wait", "-t"],
    &["wait", "--url", "next.html"],
    &["wait", "-u"],
    &["wait", "--ms", "250"],
    &["wait", "--ms"],
    &["wait", "--ms", "x"],
    &["wait", "500"],
    &["wait", "#ready"],
    // App & config.
    &["launch"],
    &["launch", "https://a", "https://b", "--background", "--fresh"],
    &["launch", "-b"],
    &["launch", "--bogus"],
    &["config"],
    &["config", "show"],
    &["config", "path"],
    &["config", "list"],
    &["config", "keys"],
    &["config", "get", "transparency"],
    &["config", "get"],
    &["config", "set", "transparency", "high"],
    &["config", "set", "transparency"],
    &["config", "set"],
    &["config", "reset"],
    &["config", "reset", "pages.scheme"],
    &["config", "bogus"],
    &["keys"],
    &["shortcuts", "list"],
    &["keybindings", "path"],
    &["keys", "get", "sidebar.toggle"],
    &["keys", "get"],
    &["keys", "set", "sidebar.toggle", "cmd+b", "cmd+shift+b", "--replace"],
    &["keys", "set", "sidebar.toggle", "cmd+b", "-f"],
    &["keys", "set", "sidebar.toggle", "cmd+b", "--force"],
    &["keys", "set", "sidebar.toggle"],
    &["keys", "set", "sidebar.toggle", "cmd+b", "--bogus"],
    &["keys", "unbind", "sidebar.toggle"],
    &["keys", "clear", "sidebar.toggle"],
    &["keys", "unbind"],
    &["keys", "reset"],
    &["keys", "reset", "sidebar.toggle"],
    &["keys", "bogus"],
    &["theme"],
    &["appearance", "show"],
    &["theme", "transparency", "high"],
    &["theme", "glass"],
    &["theme", "scheme", "dark"],
    &["theme", "pages"],
    &["theme", "private-look", "night"],
    &["theme", "private"],
    &["theme", "space-color", "blue"],
    &["theme", "color", "#112233"],
    &["theme", "colour"],
    &["theme", "bogus"],
    &["extensions"],
    &["ext", "list"],
    &["extensions", "add", "./ext"],
    &["extensions", "add"],
    &["extensions", "remove", "./ext"],
    &["extensions", "rm"],
    &["extensions", "pin", "abc"],
    &["extensions", "pin"],
    &["extensions", "unpin", "abc"],
    &["extensions", "unpin"],
    &["extensions", "bogus"],
    &["extensions", "load", "./ext"],
    &["extensions", "load"],
    &["extensions", "shortcuts"],
    &["extensions", "shortcuts", "uBlock"],
    &["extensions", "shortcut", "uBlock", "popup", "cmd+shift+u"],
    &["extensions", "shortcut", "uBlock", "popup", "none"],
    &["extensions", "shortcut", "uBlock", "popup", "shift+u"],
    &["extensions", "shortcut", "uBlock", "popup"],
    &["extensions", "shortcut-scope", "uBlock", "popup", "global"],
    &["extensions", "shortcut-scope", "uBlock", "popup", "sideways"],
    &["extensions", "uninstall", "uBlock"],
    &["extensions", "uninstall", "uBlock", "--yes"],
    &["mods"],
    &["mod", "list"],
    &["mods", "path"],
    &["mods", "enable"],
    &["mods", "disable"],
    &["mods", "bogus"],
    &["session"],
    &["sessions", "list"],
    &["session", "stop", "dev"],
    &["session", "close", "dev"],
    &["session", "stop"],
    &["session", "stop-all"],
    &["session", "clear"],
    &["session", "bogus"],
    &["install-cli"],
    &["install-cli", "/tmp/bin"],
];

const INVOCATIONS: &[&[&str]] = &[
    &[],
    &["-psn_0_12345"],
    &["--snap", "out.png"],
    &["--tree", "t.json"],
    &["--list-scenes"],
    &["--scene", "bar"],
    &["--script", "s.json"],
    &["--video", "v"],
    &["--check-trace", "a.jsonl"],
    &["--record-trace", "a.jsonl"],
    &["--bench"],
    &["--type=renderer"],
    &["tabs", "--type=gpu"],
    &["tabs"],
    &["--json", "status"],
];

fn render() -> String {
    let mut out = String::new();
    out.push_str("== HELP_OVERVIEW\n");
    out.push_str(HELP_OVERVIEW);
    out.push_str("== is_cli_invocation\n");
    for args in INVOCATIONS {
        let v: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        out.push_str(&format!("{args:?} => {}\n", is_cli_invocation(&v)));
    }
    out.push_str("== parse_args\n");
    for args in TABLE {
        let v: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        out.push_str(&format!("{args:?}\n  => {:?}\n", parse_args(&v)));
    }
    out.push_str("== page scripts\n");
    for only in [false, true] {
        out.push_str(&format!("snapshot_js({only})\n{}\n", snapshot_js(only)));
    }
    for t in ["@e1", "e12", "#q \"x\""] {
        out.push_str(&format!("resolve_target_js({t:?})\n{}\n", resolve_target_js(t)));
        for clear in [false, true] {
            out.push_str(&format!("focus_target_js({t:?}, {clear})\n{}\n", focus_target_js(t, clear)));
        }
    }
    for sel in [None, Some("main \"x\"")] {
        out.push_str(&format!("text_js({sel:?})\n{}\n", text_js(sel)));
    }
    for dir in [ScrollDir::Down, ScrollDir::Up, ScrollDir::Top, ScrollDir::Bottom, ScrollDir::Left, ScrollDir::Right] {
        for sel in [None, Some("#list")] {
            out.push_str(&format!("scroll_js({dir:?}, 120, {sel:?})\n{}\n", scroll_js(&dir, 120, sel)));
        }
    }
    for spec in [
        WaitSpec::Selector { selector: "#a \"b\"".into() },
        WaitSpec::Text { text: "Loaded".into() },
        WaitSpec::Url { contains: "next.html".into() },
        WaitSpec::Ms { ms: 5 },
    ] {
        out.push_str(&format!("wait_condition_js({spec:?}) => {}\n", wait_condition_js(&spec)));
    }
    out.push_str("== keys\n");
    for k in [
        "Enter", "return", "tab", "Escape", "esc", "backspace", "delete", "del", "space", "up", "ArrowDown", "left",
        "arrowright", "home", "end", "pageup", "pagedown", "a", "A", "7", "/", "cmd+a", "ctrl+shift+k", "alt+x",
        "opt+option+control+meta+super+command+shift+z", "shift+a", "", "+", "bogus+a", "F13", "cmd+",
    ] {
        out.push_str(&format!("{k:?} => {:?}\n", parse_key_combo(k)));
    }
    out.push_str("== base64\n");
    for b in ["SGVsbG8sIFdvcmxkIQ==", "YWJj\n", "", "!!!", "QQ"] {
        out.push_str(&format!("{b:?} => {:?}\n", decode_base64(b)));
    }
    out.push_str("== format_snapshot_human\n");
    let node = |r: Option<&str>, role: &str, name: &str, value: Option<&str>, href: Option<&str>, depth| SnapshotNode {
        ref_id: r.map(Into::into),
        role: role.into(),
        name: name.into(),
        value: value.map(Into::into),
        href: href.map(Into::into),
        tag: "x".into(),
        interactive: r.is_some(),
        depth,
        kind: None,
        disabled: false,
    };
    let snaps = [
        SnapshotResult { url: String::new(), title: String::new(), nodes: vec![], frames: 0 },
        SnapshotResult { url: "https://e.com/".into(), title: String::new(), nodes: vec![], frames: 0 },
        SnapshotResult {
            url: "https://e.com/".into(),
            title: "E".into(),
            frames: 0,
            nodes: vec![
                node(None, "heading", "E \"q\"", None, None, 0),
                node(Some("e1"), "link", "More", None, Some("https://iana.org"), 1),
                node(Some("e2"), "textbox", "", Some("v"), Some(""), 9),
                node(Some("e3"), "checkbox", "Agree", Some(""), None, 2),
            ],
        },
    ];
    for s in &snaps {
        out.push_str(&format_snapshot_human(s));
        out.push_str("--\n");
    }
    out
}

#[test]
fn cli_parse_surface_matches_golden() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli_parse.golden");
    let got = render();
    if std::env::var_os("LOINTAIN_BLESS").is_some() {
        std::fs::write(&path, &got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).expect("golden file (bless with LOINTAIN_BLESS=1)");
    if got != want {
        let first = got.lines().zip(want.lines()).position(|(a, b)| a != b);
        panic!("parse surface changed (first differing line {first:?}); bless with LOINTAIN_BLESS=1 if intended");
    }
}
