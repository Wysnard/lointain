//! `config.toml` and `keys.toml` changed while the app runs: a broken file is an error, never a
//! panic, and rebound keys act at once.

use crate::common::*;
use lointain_core::config::Config;
use rune::{Key, Mods};

/// Scenario 18: Live `config.toml` & `keys.toml` disk reload & malformed/conflicting resilience.
#[test]
fn scenario_18_live_config_and_keys_reload_resilience() {
    let guard = TempDirGuard::new("config-reload");
    let dir = guard.0.clone();
    std::fs::write(dir.join("config.toml"), "[tabs]\nsleep_after = 15\n").unwrap();
    std::fs::write(dir.join("keys.toml"), "\"bar.open\" = \"\"\n\"tab.close\" = [\"cmd+t\", \"cmd+w\"]\n").unwrap();

    let (engine, _replay) = lointain_engine::seam::Replay::shared(vec![]);
    let mut s = lointain::state::State::with(
        dir.clone(),
        Config::default(),
        lointain_core::theme::Theme::default_theme(),
        lointain_core::Browser::new_profile(),
        vec![],
        engine,
    );
    s.bar_inline = true;
    let sp = s.b.active_space;
    let _ = s.b.new_tab(sp, "https://one.example/");
    let _ = s.b.new_tab(sp, "https://two.example/");
    let mut rt = runtime_for(s, (1320.0, 860.0));

    // Trigger real disk reload via `reload_files` and verify both files applied.
    rt.update(|s, _| s.reload_files = true);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.config().tabs.sleep_after, 15, "config.toml disk change must reload");
    let tabs_before = rt.state.b.tabs.len();
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(!rt.state.bar.open, "unbound bar.open from keys.toml must not open Command Bar on Cmd+T");
    assert_eq!(rt.state.b.tabs.len(), tabs_before - 1, "rebound tab.close on Cmd+T must close active tab");

    // Write malformed config.toml and keys.toml to disk: reload must surface error without panicking
    // or wiping the last good config/keys.
    std::fs::write(dir.join("config.toml"), "[[[broken toml\n[tabs]\nsleep_after = \"nan\"\n").unwrap();
    std::fs::write(dir.join("keys.toml"), "not = [valid\n").unwrap();
    rt.update(|s, _| s.reload_files = true);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.config().tabs.sleep_after, 15, "broken config.toml must keep last good config");
    assert!(rt.state.toast.active().is_some(), "broken disk reload must notify user");
    // Open Settings while applying a clean fix on disk.
    std::fs::write(dir.join("config.toml"), "[tabs]\nsleep_after = 45\n").unwrap();
    std::fs::write(dir.join("keys.toml"), "").unwrap();
    rt.update(|s, _| s.reload_files = true);
    send_key(&mut rt, Key::Command(','), Mods { cmd: true, ..Mods::default() });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.config().tabs.sleep_after, 45, "fixed config.toml must apply cleanly");
    assert_state_invariants(&rt.state, "scenario_18");
}
