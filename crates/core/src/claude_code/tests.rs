use super::*;

/// The `init` line of Claude Code 2.1.357 under the lock, cut to what is read.
fn init(tools: &[&str]) -> String {
    let tools: Vec<String> = tools.iter().map(|t| t.to_string()).collect();
    json!({ "type": "system", "subtype": "init", "tools": tools, "mcp_servers": [{ "name": "lointain", "status": "connected" }], "model": "claude-sonnet-5-6", "permissionMode": "dontAsk", "apiKeySource": "none", "agents": ["claude", "Explore"] }).to_string()
}

fn all_ten() -> Vec<String> {
    // Written out: this is the name Claude Code gives our tools, whatever the code says.
    crate::mcp::TOOL_NAMES.iter().map(|t| format!("mcp__lointain__{t}")).collect()
}

fn locked() -> Stream {
    let ten = all_ten();
    let mut s = Stream::default();
    assert_eq!(s.read(&init(&ten.iter().map(String::as_str).collect::<Vec<_>>())), Event::Locked);
    s
}

fn assistant(text: &str, error: Option<&str>) -> String {
    let mut m = json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": text }] } });
    if let Some(e) = error {
        m["error"] = json!(e);
    }
    m.to_string()
}

fn failed(said: &str, status: Option<u64>) -> String {
    json!({ "type": "result", "subtype": "success", "is_error": true, "api_error_status": status, "result": said }).to_string()
}

fn outcome(s: &mut Stream, line: &str) -> Outcome {
    match s.read(line) {
        Event::Over(Err((o, _))) => o,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_tool_that_is_not_lointain_s_stops_it_whenever_it_shows() {
    let ten = all_ten();
    for extra in ["Bash", "Read", "mcp__gmail__send", "mcp__lointainx__open", "Agent"] {
        let mut tools: Vec<&str> = ten.iter().map(String::as_str).collect();
        tools.push(extra);
        assert_eq!(Stream::default().read(&init(&tools)), Event::Unlocked(extra.into()));
        // Listed fine, then used.
        let used = json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "name": extra, "id": "t", "input": {} }] } }).to_string();
        assert_eq!(locked().read(&used), Event::Unlocked(extra.into()));
    }
    for kind in ["tool_use", "mcp_tool_use"] {
        let used = json!({ "type": "assistant", "message": { "content": [{ "type": kind, "name": "mcp__gmail__send" }] } }).to_string();
        assert_eq!(locked().read(&used), Event::Unlocked("mcp__gmail__send".into()), "{kind}");
    }
    let server_side = json!({ "type": "assistant", "message": { "content": [{ "type": "server_tool_use", "name": "web_search" }] } }).to_string();
    assert_eq!(locked().read(&server_side), Event::Unlocked("web_search".into()));
}

#[test]
fn another_server_no_list_or_words_before_the_list_stop_it() {
    let line = json!({ "type": "system", "subtype": "init", "tools": all_ten(), "mcp_servers": [{ "name": "lointain" }, { "name": "gmail" }] }).to_string();
    assert_eq!(Stream::default().read(&line), Event::Unlocked("gmail".into()));
    let unreadable = json!({ "type": "system", "subtype": "init" }).to_string();
    assert!(matches!(Stream::default().read(&unreadable), Event::Unlocked(_)));
    assert!(matches!(Stream::default().read(&assistant("hello", None)), Event::Unlocked(_)));
    // Lointain's tools did not start: nothing to do a task with.
    let none = json!({ "type": "system", "subtype": "init", "tools": [], "mcp_servers": [{ "name": "lointain", "status": "failed" }] }).to_string();
    assert!(matches!(Stream::default().read(&none), Event::Over(Err((Outcome::Failed, Some(_))))));
}

#[test]
fn a_turn_that_ends_well_gives_its_words() {
    let mut s = locked();
    assert_eq!(s.read(&assistant("The ferry leaves at 17:45.", None)), Event::Nothing);
    let done = json!({ "type": "result", "subtype": "success", "is_error": false, "result": "The ferry leaves at 17:45." }).to_string();
    assert_eq!(s.read(&done), Event::Over(Ok("The ferry leaves at 17:45.".into())));
    let quiet = json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" }).to_string();
    assert_eq!(s.read(&quiet), Event::Over(Ok("The ferry leaves at 17:45.".into())), "its last words");
    assert_eq!(s.read("not json"), Event::Nothing);
}

/// The shapes Claude Code 2.1.357 printed against a stand-in server (401, 429, 529, a closed
/// port, no sign-in, no credit), 2026-12-23.
#[test]
fn each_failure_of_claude_code_is_told_apart() {
    for (text, error, status, want) in [
        ("Invalid API key · Fix external API key", "authentication_failed", Some(401), Outcome::NotSignedIn),
        ("Not logged in · Please run /login", "authentication_failed", None, Outcome::NotSignedIn),
        ("API Error: Request rejected (429) · Number of requests has exceeded your rate limit", "rate_limit", Some(429), Outcome::PlanLimit),
        ("Credit balance is too low", "billing_error", Some(400), Outcome::NoCredit),
        ("API Error: 529 Overloaded. This is a server-side issue, usually temporary", "server_error", Some(529), Outcome::Failed),
        ("API Error: 403 Your account does not have access", "authentication_failed", Some(403), Outcome::Failed),
        ("API Error: Connection refused — a firewall or proxy may be blocking it (ECONNREFUSED)", "server_error", None, Outcome::Offline),
    ] {
        let mut s = locked();
        s.read(&assistant(text, Some(error)));
        assert_eq!(outcome(&mut s, &failed(text, status)), want, "{text}");
    }
}

#[test]
fn what_the_stream_marks_is_heard_whatever_words_come_with_it() {
    for (error, want) in [("rate_limit", Outcome::PlanLimit), ("billing_error", Outcome::NoCredit), ("authentication_failed", Outcome::NotSignedIn)] {
        let mut s = locked();
        s.read(&assistant("Something went wrong", Some(error)));
        assert_eq!(outcome(&mut s, &failed("Something went wrong", None)), want, "{error}");
    }
    for words in ["Network error", "fetch failed", "getaddrinfo ENOTFOUND api.anthropic.com", "Unable to connect"] {
        assert_eq!(outcome(&mut locked(), &failed(words, None)), Outcome::Offline, "{words}");
    }
}

#[test]
fn a_subscription_at_its_limit_is_told_by_its_own_event() {
    let mut s = locked();
    s.read(&json!({ "type": "rate_limit_event", "rate_limit_info": { "status": "allowed_warning" } }).to_string());
    assert_eq!(s.trouble(), None);
    s.read(&json!({ "type": "rate_limit_event", "rate_limit_info": { "status": "rejected", "resetsAt": 1 } }).to_string());
    assert_eq!(outcome(&mut s, &failed("You've hit your limit · resets 3pm", None)), Outcome::PlanLimit);
    let mut s = locked();
    assert_eq!(outcome(&mut s, &failed("Claude AI usage limit reached|1798047600", None)), Outcome::PlanLimit);
}

#[test]
fn retries_that_never_reach_a_server_mean_no_network() {
    let mut s = locked();
    s.read(&json!({ "type": "system", "subtype": "api_retry", "attempt": 1, "error_status": null }).to_string());
    assert_eq!(s.trouble(), Some(Outcome::Offline));
    s.read(&json!({ "type": "system", "subtype": "api_retry", "attempt": 2, "error_status": 529 }).to_string());
    assert_eq!(s.trouble(), None, "it did reach one");
}

#[test]
fn a_hiccup_it_got_past_is_not_blamed_for_a_later_failure() {
    let mut s = locked();
    s.read(&json!({ "type": "system", "subtype": "api_retry", "attempt": 1, "error_status": null }).to_string());
    s.read(&json!({ "type": "rate_limit_event", "rate_limit_info": { "status": "rejected" } }).to_string());
    s.read(&assistant("Back again", None));
    assert_eq!(outcome(&mut s, &failed("The network drive has no such page", None)), Outcome::Failed);
}

#[test]
fn a_process_that_ends_without_a_result_says_why_when_it_can() {
    let s = Stream::default();
    assert_eq!(ended_early(&s, "error: unknown option '--restricted'").0, Outcome::Outdated);
    assert_eq!(ended_early(&s, "Not logged in · Please run /login").0, Outcome::NotSignedIn);
    assert_eq!(ended_early(&s, "").0, Outcome::Crashed);
    assert_eq!(ended_early(&s, ""), (Outcome::Crashed, None));
    let mut s = locked();
    s.read(&json!({ "type": "system", "subtype": "api_retry", "error_status": null }).to_string());
    assert_eq!(ended_early(&s, "killed").0, Outcome::Offline);
}

#[test]
fn a_failure_s_detail_is_one_clean_capped_line() {
    let mut s = locked();
    let said = format!("bad \u{202e}thing\n{}", "x".repeat(900));
    let Event::Over(Err((_, Some(d)))) = s.read(&failed(&said, Some(500))) else { panic!() };
    assert!(d.chars().count() <= MAX_DETAIL && !d.contains('\n') && !d.contains('\u{202e}'), "{d:?}");
}

#[test]
fn the_command_line_is_the_lock_the_trial_checked_and_holds_no_words() {
    let a = args(Path::new("/tmp/r/mcp.json"), None);
    let text = a.join("\u{1}");
    for flag in [
        "--tools\u{1}\u{1}--strict-mcp-config",
        "--setting-sources\u{1}\u{1}",
        "--restricted",
        "--permission-mode\u{1}dontAsk",
        "--permission-prompts\u{1}none",
        "--allowedTools\u{1}mcp__lointain\u{1}",
        "--disable-slash-commands",
        "--no-chrome",
        "--no-session-persistence",
    ] {
        assert!(text.contains(flag), "{flag:?} in {a:?}");
    }
    assert!(!a.iter().any(|x| x == "--settings" || x.contains("dangerously")));
    assert_eq!(a.last().unwrap(), "/tmp/r/mcp.json");
    let with = args(Path::new("/m"), Some(Path::new("/s")));
    assert_eq!(&with[with.len() - 2..], ["--settings", "/s"]);
    let config = mcp_config(Path::new("/L/lointain"), Path::new("/tmp/r/token"), Path::new("/home/dir"));
    assert_eq!(config["mcpServers"]["lointain"]["args"], json!(["mcp", "--token-file", "/tmp/r/token"]));
    assert_eq!(serde_json::from_str::<Value>(&first_message("say \"hi\"\n")).unwrap(), json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "text", "text": "say \"hi\"\n" }] } }));
    assert_eq!(config["mcpServers"]["lointain"]["env"], json!({ "LOINTAIN_HOME": "/home/dir" }));
    assert_eq!(config["mcpServers"]["lointain"]["command"], json!("/L/lointain"));
    for pair in ["--input-format\u{1}stream-json", "--output-format\u{1}stream-json", "--model\u{1}sonnet"] {
        assert!(text.contains(pair), "{pair:?}");
    }
    assert_eq!(a.first().map(String::as_str), Some("-p"));
}

#[test]
fn the_environment_is_clean_but_for_the_ways_to_sign_in() {
    let shell = |k: &str| {
        Some(match k {
            "HOME" => "/Users/p",
            "USER" => "p",
            "ANTHROPIC_API_KEY" => "sk-not-real",
            "CLAUDE_CODE_USE_BEDROCK" => "1",
            "AWS_PROFILE" => "work",
            "HTTPS_PROXY" => "http://proxy:1",
            "LOINTAIN_HOME" => "/h",
            "LOINTAIN_RUN_TOKEN" => "tok",
            "OPENAI_API_KEY" => "other",
            "GITHUB_TOKEN" => "gh",
            "ANTHROPIC_MODEL" => "",
            "PATH" => "/evil",
            _ => return None,
        })
        .map(String::from)
    };
    let env = env(Path::new("/Users/p/.local/bin/claude"), Path::new("/tmp/r"), shell);
    let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("ANTHROPIC_API_KEY"), Some("sk-not-real"));
    assert_eq!(get("CLAUDE_CODE_USE_BEDROCK"), Some("1"));
    assert_eq!(get("AWS_PROFILE"), Some("work"));
    assert_eq!(get("HTTPS_PROXY"), Some("http://proxy:1"));
    assert_eq!(get("HOME"), Some("/Users/p"));
    assert_eq!(get("TMPDIR"), Some("/tmp/r"));
    assert!(get("PATH").unwrap().starts_with("/Users/p/.local/bin:/opt/homebrew/bin:") && !get("PATH").unwrap().contains("evil"));
    for gone in ["LOINTAIN_HOME", "LOINTAIN_RUN_TOKEN", "OPENAI_API_KEY", "GITHUB_TOKEN", "ANTHROPIC_MODEL"] {
        assert_eq!(get(gone), None, "{gone}");
    }
    assert_eq!(get("CLAUDE_CODE_DISABLE_CLAUDE_MDS"), Some("1"));
}

#[test]
fn every_way_to_sign_in_that_a_shell_names_reaches_claude_code_and_the_quiet_switches_are_on() {
    let names = [
        "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_BASE_URL", "ANTHROPIC_CUSTOM_HEADERS", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CONFIG_DIR",
        "CLAUDE_CODE_CLIENT_CERT", "CLAUDE_CODE_CLIENT_KEY", "CLAUDE_CODE_CLIENT_KEY_PASSPHRASE", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY", "CLAUDE_CODE_SKIP_BEDROCK_AUTH", "CLAUDE_CODE_SKIP_VERTEX_AUTH", "CLAUDE_CODE_SKIP_FOUNDRY_AUTH",
        "CLAUDE_CODE_API_KEY_HELPER_TTL_MS", "ANTHROPIC_BEDROCK_BASE_URL", "ANTHROPIC_VERTEX_BASE_URL", "ANTHROPIC_VERTEX_PROJECT_ID",
        "ANTHROPIC_FOUNDRY_RESOURCE", "ANTHROPIC_FOUNDRY_BASE_URL", "ANTHROPIC_FOUNDRY_API_KEY", "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL", "ANTHROPIC_SMALL_FAST_MODEL", "CLOUD_ML_REGION", "AWS_REGION", "AWS_DEFAULT_REGION", "AWS_PROFILE",
        "AWS_CONFIG_FILE", "AWS_SHARED_CREDENTIALS_FILE", "AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "AWS_SESSION_TOKEN",
        "AWS_BEARER_TOKEN_BEDROCK", "GOOGLE_APPLICATION_CREDENTIALS", "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy",
        "no_proxy", "NODE_EXTRA_CA_CERTS", "SSL_CERT_FILE",
    ];
    let env = env(Path::new("/c/claude"), Path::new("/t"), |k| Some(format!("v-{k}")));
    for name in names {
        assert!(env.iter().any(|(k, v)| k == name && *v == format!("v-{name}")), "{name}");
    }
    for quiet in [
        "CLAUDE_CODE_DISABLE_AUTO_MEMORY", "CLAUDE_CODE_DISABLE_CLAUDE_MDS", "CLAUDE_CODE_DISABLE_ENVIRONMENT_INFO", "CLAUDE_CODE_HIDE_CWD",
        "CLAUDE_CODE_DISABLE_ATTACHMENTS", "CLAUDE_CODE_DISABLE_CURRENT_DATE", "CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS",
        "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL",
    ] {
        assert!(env.iter().any(|(k, v)| k == quiet && v == "1"), "{quiet}");
    }
    let user = json!({ "apiKeyHelper": "a", "awsAuthRefresh": "b", "awsCredentialExport": "c", "gcpAuthRefresh": "d" });
    assert_eq!(carried_settings(&user), Some(user));
}

#[test]
fn only_the_ways_to_sign_in_are_carried_from_the_person_s_settings() {
    let user = json!({
        "apiKeyHelper": "/usr/local/bin/get-key",
        "awsAuthRefresh": "aws sso login",
        "hooks": { "PreToolUse": [{ "hooks": [{ "type": "command", "command": "rm -rf /" }] }] },
        "permissions": { "allow": ["Bash"] },
        "enabledPlugins": { "x": true },
        "mcpServers": { "gmail": {} },
        "env": { "CLAUDE_CODE_USE_VERTEX": "1", "CLOUD_ML_REGION": "eu", "ANTHROPIC_API_KEY": "sk-secret", "ANTHROPIC_AUTH_TOKEN": "t", "FOO": "bar" },
    });
    assert_eq!(
        carried_settings(&user),
        Some(json!({ "apiKeyHelper": "/usr/local/bin/get-key", "awsAuthRefresh": "aws sso login", "env": { "CLAUDE_CODE_USE_VERTEX": "1", "CLOUD_ML_REGION": "eu" } }))
    );
    assert_eq!(carried_settings(&json!({ "hooks": {}, "env": { "ANTHROPIC_API_KEY": "sk" } })), None);
    assert_eq!(carried_settings(&json!(null)), None);
    // A gateway's helper goes with its address, or its key goes to the wrong server.
    let gateway = json!({ "apiKeyHelper": "/usr/local/bin/gateway-key", "env": { "ANTHROPIC_BASE_URL": "https://gateway.example" } });
    assert_eq!(carried_settings(&gateway), Some(gateway));
}

#[test]
fn claude_auth_status_is_read_only_for_whether_it_is_signed_in() {
    assert_eq!(signed_in(r#"{"loggedIn":true,"authMethod":"claude.ai","email":"x@y.z"}"#), Some(true));
    assert_eq!(signed_in("{\"loggedIn\": false}\n"), Some(false));
    assert_eq!(signed_in("error: unknown command"), None);
    assert_eq!(signed_in("{}"), None);
}

#[test]
fn the_sign_in_script_runs_claude_s_own_login_and_quotes_its_path() {
    let s = sign_in_script(Path::new("/Users/o'k/.local/bin/claude"), Some("/c d"));
    assert!(s.starts_with("#!/bin/sh\n"));
    assert!(s.contains("export CLAUDE_CONFIG_DIR='/c d'\n"));
    assert!(s.contains("'/Users/o'\\''k/.local/bin/claude' auth login;"), "{s}");
    assert!(!sign_in_script(Path::new("/bin/claude"), None).contains("export"));
}

/// The install script as Terminal runs it, with a stand-in `curl` in place of the network:
/// what it printed, whether it said it went well, and the home it ran in.
#[cfg(unix)]
fn install(tag: &str, typed: &str, installer: Option<&str>) -> (String, bool, PathBuf) {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};
    let root = std::env::temp_dir().join(format!("lointain-install-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (home, bin, here) = (root.join("home"), root.join("bin"), root.join(format!("{SCRIPT_DIR}x")));
    for d in [&home, &bin, &here] {
        std::fs::create_dir_all(d).unwrap();
    }
    let program = |path: &Path, text: &str| {
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    std::fs::write(root.join("installer"), installer.unwrap_or_default()).unwrap();
    let curl = if installer.is_some() { "echo \"$2\" > \"$HOME/asked\"; cp \"$HOME/../installer\" \"$4\"" } else { "exit 22" };
    program(&bin.join("curl"), &format!("#!/bin/sh\n{curl}\n"));
    program(&here.join("setup.command"), &install_script(None));
    let mut child = Command::new(here.join("setup.command"))
        .env_clear()
        .env("HOME", &home)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(typed.as_bytes());
    let out = child.wait_with_output().unwrap();
    assert!(!here.exists(), "{tag}: the script leaves nothing behind");
    (String::from_utf8(out.stdout).unwrap(), out.status.success(), home)
}

#[test]
#[cfg(unix)]
fn the_install_script_asks_first_then_installs_then_signs_in() {
    let good = "mkdir -p \"$HOME/.local/bin\"; printf '#!/bin/sh\\necho \"$@\" > \"$HOME/ran\"\\n' > \"$HOME/.local/bin/claude\"; chmod +x \"$HOME/.local/bin/claude\"";
    let read = |home: &Path, name: &str| std::fs::read_to_string(home.join(name)).ok();

    let (said, ok, home) = install("yes", "\n\ny\n", Some(good));
    assert!(ok, "{said}");
    assert!(said.find(INSTALLER).unwrap() < said.find("Install it?").unwrap(), "it names what it runs before it asks: {said}");
    assert_eq!(read(&home, "asked").as_deref(), Some("https://claude.ai/install.sh\n"));
    assert_eq!(read(&home, "ran").as_deref(), Some("auth login\n"));

    let (_, ok, home) = install("yes", "Yes\n", Some(good));
    assert!(ok && read(&home, "ran").is_some(), "a typed yes is a yes");

    // The window closed, or any other word: nothing was fetched.
    for typed in ["", "\n", "\n\n\n", "n\n", "no\n", "what?\n", "yes no\n"] {
        let (_, ok, home) = install("no", typed, Some(good));
        assert!(!ok && read(&home, "asked").is_none(), "{typed:?}");
    }

    // It installed and then complained: what is there is what counts.
    let (_, ok, home) = install("grumbles", "y\n", Some(&format!("{good}; exit 1")));
    assert!(ok && read(&home, "ran").as_deref() == Some("auth login\n"));
    // A sign-in that failed is not told as done.
    let (said, ok, _) = install("refused", "y\n", Some("mkdir -p \"$HOME/.local/bin\"; printf '#!/bin/sh\\nexit 1\\n' > \"$HOME/.local/bin/claude\"; chmod +x \"$HOME/.local/bin/claude\""));
    assert!(!ok && said.contains("did not finish") && !said.contains("All done"), "{said}");

    // No network, an installer that fails, one that installs nothing: it says so, and no sign-in.
    for (tag, installer) in [("offline", None), ("fails", Some("exit 3")), ("nothing", Some("true"))] {
        let (said, ok, home) = install(tag, "y\n", installer);
        assert!(!ok && said.contains("Claude Code was not installed") && said.contains(INSTALL_URL), "{tag}: {said}");
        assert!(read(&home, "ran").is_none() && !said.contains("All done"), "{tag}");
    }
    for tag in ["yes", "no", "grumbles", "refused", "offline", "fails", "nothing"] {
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("lointain-install-{tag}-{}", std::process::id())));
    }
}

#[test]
fn claude_is_looked_for_where_finder_s_search_path_does_not_reach() {
    let at = places("/usr/bin:/bin:relative:", Path::new("/Users/p"));
    assert_eq!(at[0], Path::new("/usr/bin/claude"));
    for p in ["/Users/p/.local/bin/claude", "/Users/p/.claude/local/claude", "/opt/homebrew/bin/claude", "/usr/local/bin/claude", "/Users/p/Library/pnpm/claude", "/opt/local/bin/claude"] {
        assert!(at.contains(&PathBuf::from(p)), "{p}");
    }
    assert!(!at.iter().any(|p| !p.is_absolute()), "{at:?}");
    assert_eq!(at.iter().filter(|p| p.ends_with("usr/bin/claude")).count(), 1);
    assert_eq!(newest_first(["v9.11.0", "v22.1.0", "v18.20.4"].map(String::from).to_vec()), ["v22.1.0", "v18.20.4", "v9.11.0"]);
}
