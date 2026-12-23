//! Luau mods (`crates/app/src/mods.rs`) that misbehave: the sandbox, the time limit and the cap on
//! what one run may do.

use crate::common::TempDirGuard;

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
