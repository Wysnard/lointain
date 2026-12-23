//! A mods folder (`crates/app/src/mods.rs`) as the app loads it: a broken mod is reported, and one
//! run may only do so much. The sandbox and the time limit are unit tests in `mods.rs` itself.

use crate::common::TempDirGuard;

/// Scenario 22: a mods folder with one broken mod and one tab bomb.
#[test]
fn scenario_22_a_broken_mod_is_reported_and_one_run_is_capped() {
    let dir = std::env::temp_dir().join(format!(
        "lointain-break-mods-{}",
        std::thread::current().name().unwrap_or("test").replace("::", "-")
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _guard = TempDirGuard(dir.clone());

    // One lointain.open call past MAX_EFFECTS in 1 run -> must be refused
    std::fs::write(
        dir.join("tabbomb.luau"),
        format!(
            r#"lointain.command({{ id = "bomb", title = "Bomb" }}, function() for i = 1, {} do lointain.open("https://example.com/" .. i) end end)"#,
            lointain::mods::MAX_EFFECTS + 1
        ),
    )
    .unwrap();
    // Syntax error mod -> must be recorded in problems, not panic
    std::fs::write(dir.join("broken.luau"), "function ((( broken").unwrap();

    let mods = lointain::mods::Mods::load(&dir);
    assert!(mods.problems.iter().any(|p| p.contains("broken.luau")), "broken mod must be reported in problems");

    let bomb_err = mods.run("tabbomb:bomb", lointain::mods::Snapshot::default()).unwrap_err();
    assert!(
        bomb_err.contains(&lointain::mods::MAX_EFFECTS.to_string()),
        "one tab past MAX_EFFECTS must be refused, got: {bomb_err}"
    );
}
