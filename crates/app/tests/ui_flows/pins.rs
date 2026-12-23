//! Pinned tabs beside splits, long folder names and more Spaces than the footer shows.

use crate::common::*;
use lointain_core::commands::Action;
use lointain_core::model::{Section, Side};
use rune::{Key, Mods, Tx};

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
