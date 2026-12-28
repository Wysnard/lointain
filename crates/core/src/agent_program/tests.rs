use super::*;

#[test]
fn the_sign_in_script_runs_the_agent_s_own_login_and_quotes_its_path() {
    for (agent, folder, login) in [(Provider::Claude, "CLAUDE_CONFIG_DIR", "claude' auth login;"), (Provider::Codex, "CODEX_HOME", "codex' login;")] {
        let s = sign_in_script(agent, &Path::new("/Users/o'k/.local/bin").join(agent.key()), Some("/c d"));
        assert!(s.starts_with("#!/bin/sh\n"));
        assert!(s.contains(&format!("export {folder}='/c d'\n")), "{s}");
        assert!(s.contains(&format!("'/Users/o'\\''k/.local/bin/{login}")), "{s}");
        assert!(!sign_in_script(agent, Path::new("/bin/x"), None).contains("export"));
    }
}

/// The install script as Terminal runs it, with a stand-in `curl` in place of the network:
/// what it printed, whether it said it went well, and the home it ran in.
#[cfg(unix)]
fn install(agent: Provider, tag: &str, typed: &str, installer: Option<&str>) -> (String, bool, PathBuf) {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};
    let root = std::env::temp_dir().join(format!("lointain-install-{}-{tag}-{}", agent.key(), std::process::id()));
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
    program(&here.join("setup.command"), &install_script(agent, None));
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
    for agent in Provider::ALL {
        installs(agent);
    }
}

#[cfg(unix)]
fn installs(agent: Provider) {
    let program = format!("$HOME/.local/bin/{}", agent.key());
    let good = &*format!("printf \"$CODEX_NON_INTERACTIVE\" > \"$HOME/quiet\"; mkdir -p \"$HOME/.local/bin\"; printf '#!/bin/sh\\necho \"$@\" > \"$HOME/ran\"\\n' > \"{program}\"; chmod +x \"{program}\"");
    let install = |tag: &str, typed: &str, installer: Option<&str>| install(agent, tag, typed, installer);
    let login = format!("{}\n", agent.sign_in());
    let read = |home: &Path, name: &str| std::fs::read_to_string(home.join(name)).ok();

    let (said, ok, home) = install("yes", "\n\ny\n", Some(good));
    assert!(ok, "{said}");
    assert!(said.find(agent.installer()).unwrap() < said.find("Install it?").unwrap(), "it names what it runs before it asks: {said}");
    assert_eq!(read(&home, "asked"), Some(format!("{}\n", agent.installer())));
    assert_eq!(read(&home, "ran").as_ref(), Some(&login));
    // Codex's own installer would end by starting Codex.
    assert_eq!(read(&home, "quiet").as_deref(), Some(if agent == Provider::Codex { "1" } else { "" }));

    let (_, ok, home) = install("yes", "Yes\n", Some(good));
    assert!(ok && read(&home, "ran").is_some(), "a typed yes is a yes");

    // The window closed, or any other word: nothing was fetched.
    for typed in ["", "\n", "\n\n\n", "n\n", "no\n", "what?\n", "yes no\n"] {
        let (_, ok, home) = install("no", typed, Some(good));
        assert!(!ok && read(&home, "asked").is_none(), "{typed:?}");
    }

    // It installed and then complained: what is there is what counts.
    let (_, ok, home) = install("grumbles", "y\n", Some(&format!("{good}; exit 1")));
    assert!(ok && read(&home, "ran").as_ref() == Some(&login));
    // A sign-in that failed is not told as done.
    let (said, ok, _) = install("refused", "y\n", Some(&format!("mkdir -p \"$HOME/.local/bin\"; printf '#!/bin/sh\\nexit 1\\n' > \"{program}\"; chmod +x \"{program}\"")));
    assert!(!ok && said.contains("did not finish") && !said.contains("All done"), "{said}");

    // No network, an installer that fails, one that installs nothing: it says so, and no sign-in.
    for (tag, installer) in [("offline", None), ("fails", Some("exit 3")), ("nothing", Some("true"))] {
        let (said, ok, home) = install(tag, "y\n", installer);
        assert!(!ok && said.contains(&format!("{} was not installed", agent.name())) && said.contains(agent.install_url()), "{tag}: {said}");
        assert!(read(&home, "ran").is_none() && !said.contains("All done"), "{tag}");
    }
    for tag in ["yes", "no", "grumbles", "refused", "offline", "fails", "nothing"] {
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("lointain-install-{}-{tag}-{}", agent.key(), std::process::id())));
    }
}

#[test]
fn each_agent_is_looked_for_where_finder_s_search_path_does_not_reach() {
    for (agent, own) in [(Provider::Claude, ".claude/local"), (Provider::Codex, ".codex/packages/standalone/current/bin")] {
        let name = agent.key();
        let at = places(agent, "/usr/bin:/bin:relative:", Path::new("/Users/p"));
        assert_eq!(at[0], Path::new("/usr/bin").join(name));
        for p in ["/Users/p/.local/bin", &format!("/Users/p/{own}"), "/opt/homebrew/bin", "/usr/local/bin", "/Users/p/Library/pnpm", "/opt/local/bin"] {
            assert!(at.contains(&Path::new(p).join(name)), "{p}");
        }
        assert!(at.iter().all(|p| p.is_absolute() && p.ends_with(name)), "{at:?}");
        assert_eq!(at.iter().filter(|p| p.starts_with("/usr/bin")).count(), 1);
    }
    assert_eq!(newest_first(["v9.11.0", "v22.1.0", "v18.20.4"].map(String::from).to_vec()), ["v22.1.0", "v18.20.4", "v9.11.0"]);
}

/// Every setting against every mix of what is installed.
#[test]
fn the_chosen_agent_is_used_and_with_none_chosen_the_first_on_this_mac() {
    use Provider::{Claude, Codex};
    for claude in [false, true] {
        for codex in [false, true] {
            let here = |p: Provider| if p == Claude { claude } else { codex };
            assert_eq!(pick("claude", here), Claude);
            assert_eq!(pick("codex", here), Codex, "chosen, it is used even before it is installed");
            for none in [AUTO, "", "gemini"] {
                assert_eq!(pick(none, here), if codex && !claude { Codex } else { Claude }, "{none:?} {claude} {codex}");
            }
        }
    }
}

#[test]
fn with_both_agents_here_the_words_say_which_it_was() {
    assert_eq!(what_happened(Outcome::NotSignedIn, Some(Provider::Claude), true), "Claude Code is not signed in.");
    assert_eq!(what_happened(Outcome::Busy, Some(Provider::Codex), true), "Codex’s server is busy.");
    for o in Outcome::ALL {
        assert_eq!(what_happened(o, Some(Provider::Codex), false), o.line());
        assert_eq!(what_happened(o, None, true), o.line());
        assert!(!what_happened(o, Some(Provider::Codex), true).to_lowercase().contains("your agent"), "{o:?}");
    }
}

#[test]
fn each_agent_is_known_by_its_key_and_its_name_and_told_its_own_way_to_update() {
    for p in Provider::ALL {
        assert_eq!(Provider::from_key(p.key()), Some(p));
        assert_eq!(crate::agent_row::provider(p.name()), Some(p), "its mark is found by the name a folder keeps");
        assert_eq!(p.other().other(), p);
        assert!(p.other() != p && p.installer().starts_with("https://") && p.install_url().starts_with("https://"));
        for o in Outcome::ALL {
            let step = next_step(o, Some(p));
            assert!(step.ends_with('.') && !step.contains(p.other().key()), "{o:?} {step}");
        }
    }
    assert!(next_step(Outcome::Outdated, Some(Provider::Codex)).contains("codex update"));
    assert!(next_step(Outcome::Outdated, Some(Provider::Claude)).contains("claude update"));
}
