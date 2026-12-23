//! `config.toml` and `keys.toml` changed while the app runs: a broken file is an error, never a
//! panic, and rebound keys act at once.

use crate::common::*;
use lointain_core::config::Config;
use lointain_core::keys::Keymap;
use rune::{Key, Mods};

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
