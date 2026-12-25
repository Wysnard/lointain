//! The tabs' numbers while ⌘ is held (`tab_numbers.rs`): when they show, that each says where its
//! key goes, and that a shortcut or an open bar shows none. How the Mac's ⌘ becomes these events:
//! `switcher.rs` in the engine.

use lointain::state::{BarMode, State};
use lointain::tab_numbers::HOLD_SECS;
use lointain_core::{Section, TabId};
use lointain_core::keys::Keymap;
use lointain_engine::Event;
use rune::Runtime;

use crate::common::{STANDARD, rect_of, run_scene, texts_in};

fn tell(rt: &mut Runtime<State>, e: Event) {
    rt.update(|s, tx| {
        s.on_engine(e, tx);
    });
    rt.frame(1.0 / 60.0);
}

fn wait(rt: &mut Runtime<State>, secs: f64) {
    for _ in 0..(secs * 60.0).ceil() as usize {
        rt.frame(1.0 / 60.0);
    }
}

fn hold(rt: &mut Runtime<State>) {
    tell(rt, Event::CommandHeld { held: true });
    wait(rt, HOLD_SECS + 0.05);
}

/// Each tab that wears a number, and the number.
fn numbers(rt: &Runtime<State>) -> Vec<(TabId, u8)> {
    let mut out = vec![];
    for id in rt.state.b.current().ordered() {
        for key in [format!("tab-{}", id.0), format!("pin-{}", id.0)] {
            let n = texts_in(rt, &key).iter().find_map(|t| t.strip_prefix('⌘')?.parse().ok());
            out.extend(n.map(|n| (id, n)));
        }
    }
    out
}

#[test]
fn each_number_is_on_the_tab_its_key_goes_to() {
    for scene in ["demo", "split"] {
        let mut rt = run_scene(scene, STANDARD, |_| {});
        assert_eq!(numbers(&rt), [], "{scene}");
        hold(&mut rt);
        let worn = numbers(&rt);
        assert_eq!(worn.len(), rt.state.numbered_slots().len().min(9), "{scene}: {worn:?}");
        for (id, n) in worn {
            let mut rt = run_scene(scene, STANDARD, |_| {});
            rt.update(|s, tx| s.shortcut(&format!("tab.{n}"), tx));
            assert_eq!(rt.state.b.current().active, Some(id), "{scene}: ⌘{n}");
        }
        tell(&mut rt, Event::CommandHeld { held: false });
        assert_eq!(numbers(&rt), [], "{scene}: let go");
    }
}

#[test]
fn the_last_of_many_tabs_is_nine_and_nothing_moves() {
    let mut rt = run_scene("demo", STANDARD, |s| {
        for i in 0..12 {
            s.b.new_tab(s.b.active_space, &format!("https://example.org/{i}")).unwrap();
        }
    });
    let slots = rt.state.numbered_slots();
    let rows = |rt: &Runtime<State>| slots.iter().map(|id| rect_of(rt, &format!("tab-{}", id.0))).collect::<Vec<_>>();
    let before = rows(&rt);
    hold(&mut rt);
    let worn = numbers(&rt);
    assert!(worn.contains(&(*slots.last().unwrap(), 9)) && worn.contains(&(slots[7], 8)), "{worn:?}");
    assert!(!worn.iter().any(|(id, _)| *id == slots[8]), "the ninth of more has no key");
    assert_eq!(rows(&rt), before);
}

#[test]
fn a_quick_shortcut_shows_none_and_a_digit_keeps_them() {
    let mut rt = run_scene("demo", STANDARD, |_| {});
    tell(&mut rt, Event::CommandHeld { held: true });
    assert_eq!(numbers(&rt), [], "not at once");
    tell(&mut rt, Event::CommandUsed);
    wait(&mut rt, 1.0);
    assert_eq!(numbers(&rt), [], "⌘C, and ⌘ still down");
    tell(&mut rt, Event::CommandHeld { held: false });

    tell(&mut rt, Event::CommandHeld { held: true });
    tell(&mut rt, Event::CommandHeld { held: false });
    wait(&mut rt, 1.0);
    assert_eq!(numbers(&rt), [], "a tap");

    hold(&mut rt);
    let worn = numbers(&rt);
    tell(&mut rt, Event::CommandUsed);
    rt.update(|s, tx| s.shortcut("tab.2", tx));
    wait(&mut rt, 0.1);
    assert_eq!(numbers(&rt), worn, "ready for the next one");
}

#[test]
fn the_open_bar_and_a_moved_shortcut_have_no_number() {
    let mut rt = run_scene("demo", STANDARD, |_| {});
    hold(&mut rt);
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    wait(&mut rt, 0.1);
    assert_eq!(numbers(&rt), [], "the digits are the bar's");

    let mut rt = run_scene("demo", STANDARD, |s| s.set_keymap(Keymap::parse("\"tab.2\" = \"ctrl+2\"\n", &[]).unwrap()));
    hold(&mut rt);
    let worn = numbers(&rt);
    assert!(!worn.is_empty() && !worn.iter().any(|(_, n)| *n == 2), "{worn:?}");
}

#[test]
fn a_closed_folder_has_no_numbers_but_next_tab_still_goes_in() {
    let mut rt = run_scene("demo", STANDARD, |s| {
        let sp = s.b.active_space;
        let first = s.b.current().tabs[0];
        s.b.create_folder(sp, "Trip", Section::Regular, &[first]).unwrap();
    });
    let folder = rt.state.b.current().folders.last().unwrap().clone();
    let inside = folder.tabs[0];
    assert!(folder.open);
    hold(&mut rt);
    let open = numbers(&rt);
    let n = open.iter().find(|(id, _)| *id == inside).expect("numbered while open").1;
    let after = open.iter().find(|(_, m)| *m == n + 1).expect("a tab after it").0;

    rt.update(|s, _| s.toggle_folder(folder.id));
    wait(&mut rt, 1.0);
    let closed = numbers(&rt);
    assert!(!closed.iter().any(|(id, _)| *id == inside));
    assert_eq!(closed.iter().map(|(_, m)| *m).collect::<Vec<_>>(), (1..open.len() as u8).collect::<Vec<_>>(), "no gap");
    rt.update(|s, tx| s.shortcut(&format!("tab.{n}"), tx));
    assert_eq!(rt.state.b.current().active, Some(after), "the next tab in sight took its number");
    rt.update(|s, tx| s.shortcut("tab.prev", tx));
    assert_eq!(rt.state.b.current().active, Some(inside));
}
