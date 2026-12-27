use super::*;
use proptest::prelude::*;

const ACTIONS: &[&str] = &["page.zoom_in", "page.dev_tools", "app.quit"];

/// The page-side table as it was before keys.toml (engine `shortcut_for`), by binding id.
fn old_page(code: i32, mods: u32) -> Option<&'static str> {
    let cmd = mods & 128 != 0;
    let shift = mods & 2 != 0;
    let ctrl = mods & 4 != 0;
    let alt = mods & 8 != 0;
    let key = |c: char| code == c as i32;
    Some(match () {
        // Added with split view, on chords the old table gave ⌘T or nothing.
        _ if cmd && alt && !shift && key('T') => "split.new_tab",
        _ if cmd && alt && !shift && code == 0xDC => "split.flip",
        // Added with the Settings screen: ⌘, (standard macOS Preferences).
        _ if cmd && !shift && !alt && !ctrl && code == 0xBC => "settings.open",
        // Added with the History Timeline tab: ⌘Y (standard macOS browser History).
        _ if cmd && !shift && !alt && !ctrl && key('Y') => "history.open",
        // Added with toast notifications: ⌃⌘. dismisses the active notification from any page.
        _ if cmd && ctrl && !shift && !alt && code == 0xBE => "toast.dismiss",
        // Added with page zoom controls: ⌘= / ⌘+ zoom in, ⌘- zoom out, ⌘0 actual size.
        _ if cmd && !alt && !ctrl && code == 0xBB => "page.zoom_in",
        _ if cmd && !shift && !alt && !ctrl && code == 0xBD => "page.zoom_out",
        _ if cmd && !shift && !alt && !ctrl && code == 0x30 => "page.zoom_reset",
        // Added with the keys in the sidebar: ⌥⌘S, on a chord the old table gave ⌘S.
        _ if cmd && alt && !shift && !ctrl && key('S') => "sidebar.focus",
        _ if alt && !cmd && !shift && !ctrl && code == 13 => "agent.open",
        _ if cmd && !shift && key('T') => "bar.open",
        _ if cmd && !shift && key('F') => "find.open",
        _ if cmd && shift && key('T') => "tab.reopen",
        _ if cmd && !shift && key('L') => "bar.edit",
        _ if cmd && !shift && key('W') => "tab.close",
        _ if cmd && !shift && key('R') => "page.reload",
        _ if cmd && !shift && key('S') => "sidebar.toggle",
        _ if cmd && shift && key('C') => "page.copy_url",
        _ if cmd && !shift && code == 0xDB => "page.back",
        _ if cmd && !shift && code == 0xDD => "page.forward",
        _ if cmd && alt && shift && code == 0x28 => "tab.move_down",
        _ if cmd && alt && shift && code == 0x26 => "tab.move_up",
        _ if cmd && ctrl && !alt && !shift && code == 0x28 => "tab.next",
        _ if cmd && ctrl && !alt && !shift && code == 0x26 => "tab.prev",
        // Moved from ⌥⌘ on purpose (that is for splits): ⌃⌘ goes to a tab or a Space.
        _ if ctrl && code == 0x09 && !shift => "tab.next",
        _ if ctrl && code == 0x09 && shift => "tab.prev",
        _ if cmd && ctrl && !alt && !shift && code == 0x27 => "space.next",
        _ if cmd && ctrl && !alt && !shift && code == 0x25 => "space.prev",
        // Added since, on purpose: ⇧⌘N (Chrome's incognito key) opens private browsing.
        _ if cmd && shift && !alt && !ctrl && key('N') => "private.open",
        // And ⌘N its normal counterpart: a new space.
        _ if cmd && !shift && !alt && !ctrl && key('N') => "space.new",
        // And the keys for keeping and letting go: ⌘ the tab, ⌃ its folder, ⇧⌘ the Space.
        _ if cmd && !shift && !alt && !ctrl && key('D') => "tab.keep",
        _ if ctrl && !cmd && !shift && !alt && key('D') => "folder.keep",
        _ if ctrl && !cmd && !shift && !alt && key('W') => "folder.let_go",
        _ if cmd && shift && !alt && !ctrl && key('W') => "space.let_go",
        _ if cmd && ctrl && !alt && !shift && (0x31..=0x39).contains(&code) => {
            ["space.1", "space.2", "space.3", "space.4", "space.5", "space.6", "space.7", "space.8", "space.9"][(code - 0x31) as usize]
        }
        _ if cmd && (0x31..=0x39).contains(&code) => ["tab.1", "tab.2", "tab.3", "tab.4", "tab.5", "tab.6", "tab.7", "tab.8", "tab.9"][(code - 0x31) as usize],
        _ => return None,
    })
}

fn new_page(map: &Keymap, code: i32, mods: u32) -> Option<String> {
    let c = Chord::from_event(code, mods)?;
    map.lookup(&c).map(str::to_string)
}

#[test]
fn every_default_chord_does_what_the_old_table_did() {
    // Postcondition: for each default chord (the exact modifiers a person presses), the new map
    // and the old fixed table agree, so nothing changes for someone without keys.toml.
    let map = Keymap::default();
    for (c, id) in &map.binds {
        assert_eq!(old_page(c.key.vk(), c.flags()), Some(id.as_str()), "{}", c.text());
    }
}

#[test]
fn the_default_map_never_takes_a_key_the_old_table_left_to_the_page() {
    // Over every key code and all 16 modifier sets: whatever the new map takes, the old one took
    // too, and for the same command.
    let map = Keymap::default();
    for code in 0..=255 {
        for mods in 0..16u32 {
            let flags = (mods & 1) * 2 + (mods & 2) * 2 + (mods & 4) * 2 + (mods & 8) * 16;
            if let Some(id) = new_page(&map, code, flags) {
                assert_eq!(old_page(code, flags), Some(id.as_str()), "code {code:#x} flags {flags}");
            }
        }
    }
}

#[test]
fn defaults_have_each_chord_once() {
    let map = Keymap::default();
    for (i, (c, _)) in map.binds.iter().enumerate() {
        assert!(map.binds[i + 1..].iter().all(|(d, _)| d != c), "{} twice", c.text());
    }
}

#[test]
fn the_shipped_file_is_the_defaults() {
    assert_eq!(Keymap::parse(DEFAULT_FILE, ACTIONS).unwrap(), Keymap::default());
}

#[test]
fn unbinding_frees_the_key_for_the_page() {
    let map = Keymap::parse("\"sidebar.toggle\" = \"\"\n", ACTIONS).unwrap();
    assert_eq!(new_page(&map, 'S' as i32, 128), None);
    assert_eq!(new_page(&map, 'T' as i32, 128).as_deref(), Some("bar.open"));
}

#[test]
fn quotes_around_the_command_are_optional() {
    let a = Keymap::parse("sidebar.toggle = \"cmd+b\"\ntab.3 = \"\"\n", ACTIONS).unwrap();
    let b = Keymap::parse("\"sidebar.toggle\" = \"cmd+b\"\n\"tab.3\" = \"\"\n", ACTIONS).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.hint("sidebar.toggle"), "⌘B");
    assert!(Keymap::parse("sidebar.nope = \"cmd+b\"\n", ACTIONS).unwrap_err().contains("\"sidebar.nope\""));
}

#[test]
fn rebinding_moves_a_key_and_takes_it_from_its_default() {
    let map = Keymap::parse("\"find.open\" = \"cmd+t\"\n\"page.dev_tools\" = \"cmd+alt+i\"\n", ACTIONS).unwrap();
    assert_eq!(new_page(&map, 'T' as i32, 128).as_deref(), Some("find.open"));
    assert_eq!(new_page(&map, 'F' as i32, 128), None);
    assert_eq!(new_page(&map, 'I' as i32, 128 + 8).as_deref(), Some("page.dev_tools"));
    assert!(map.chords("bar.open").is_empty());
}

#[test]
fn mistakes_are_named_and_refused() {
    let e = |s: &str| Keymap::parse(s, ACTIONS).unwrap_err();
    assert!(e("\"tab.close\" = \"cmd+w+x\"").contains("tab.close"));
    assert!(e("\"nope.nope\" = \"cmd+x\"").contains("nope.nope"));
    assert!(e("\"tab.close\" = \"w\"").contains("needs cmd"));
    assert!(e("\"tab.close\" = \"hyper+w\"").contains("hyper"));
    assert!(e("\"tab.close\" = \"cmd+q\"\n\"app.quit\" = \"cmd+q\"").contains("both"));
    assert!(e("\"tab.close\" = 3").contains("tab.close"));
    assert!(e("\"tab.close\" = [\"cmd+w\"").starts_with("keys.toml:"));
}

#[test]
fn chord_forms() {
    assert_eq!(Chord::parse("Cmd+Shift+T").unwrap().glyphs(), "⇧⌘T");
    assert_eq!(Chord::parse("Cmd+Shift+C").unwrap().keycaps(), vec!["⇧", "⌘", "C"]);
    assert_eq!(Chord::parse("ctrl+alt+shift+cmd+space").unwrap().keycaps(), vec!["⌃", "⌥", "⇧", "⌘", "Space"]);
    assert_eq!(Chord::parse("alt+cmd+down").unwrap().glyphs(), "⌥⌘↓");
    assert_eq!(Chord::parse("cmd++").unwrap(), Chord::parse("cmd+shift+=").unwrap(), "⌘+ is typed with shift");
    assert_eq!(Chord::parse("cmd+{").unwrap(), Chord::parse("cmd+shift+[").unwrap());
    assert!(!Chord::parse("cmd+T").unwrap().shift, "a capital letter is just the letter");
    assert_eq!(Chord::parse("f5").unwrap().key, Key::F(5));
    assert!(Chord::parse("f25").is_err());
}

fn any_key() -> impl Strategy<Value = Key> {
    prop_oneof![
        proptest::sample::select("abcdefghijklmnopqrstuvwxyz0123456789[]=-,./;'`\\".chars().collect::<Vec<_>>()).prop_map(Key::Char),
        Just(Key::Up),
        Just(Key::Down),
        Just(Key::Left),
        Just(Key::Right),
        Just(Key::Tab),
        Just(Key::Enter),
        Just(Key::Escape),
        Just(Key::Space),
        Just(Key::Backspace),
        Just(Key::Delete),
        Just(Key::Home),
        Just(Key::End),
        Just(Key::PageUp),
        Just(Key::PageDown),
        (1u8..=20).prop_map(Key::F),
    ]
}

proptest! {
    #[test]
    fn text_parses_back_and_codes_round_trip(key in any_key(), cmd: bool, ctrl: bool, alt: bool, shift: bool) {
        let c = Chord { cmd, ctrl, alt, shift, key };
        prop_assert_eq!(Key::from_vk(key.vk()), Some(key));
        prop_assert_eq!(Chord::from_event(key.vk(), c.flags()), Some(c));
        match Chord::parse(&c.text()) {
            Ok(back) => prop_assert_eq!(back, c),
            Err(_) => prop_assert!(!cmd && !ctrl && !alt && !matches!(key, Key::F(_))),
        }
    }

    #[test]
    fn a_parsed_map_never_gives_one_chord_two_commands(picks in proptest::collection::vec((0usize..27, any_key(), any::<bool>(), any::<bool>()), 0..12)) {
        let mut src = String::new();
        for (i, key, alt, shift) in &picks {
            let id = BINDINGS[*i].0;
            let c = Chord { cmd: true, ctrl: false, alt: *alt, shift: *shift, key: *key };
            src.push_str(&format!("\"{id}\" = \"{}\"\n", c.text()));
        }
        // Repeated ids are a TOML error, refused as a whole: the invariant is about what parses.
        if let Ok(map) = Keymap::parse(&src, ACTIONS) {
            for (i, (c, _)) in map.binds.iter().enumerate() {
                prop_assert!(map.binds[i + 1..].iter().all(|(d, _)| d != c));
            }
            // The bar key stays unless the file itself moves the bar or gives ⌘T to something else.
            if !src.contains("\"bar.open\"") && !src.contains("= \"cmd+t\"") {
                prop_assert_eq!(map.lookup(&Chord::parse("cmd+t").unwrap()), Some("bar.open"));
            }
        }
    }
}

/// A US keyboard as macOS reports it: the hardware key code for each character key (the index),
/// as `poke.rs` types into a page.
const US: &str = "asdfhgzxcv_bqweryt123465=97-80]ou[ip_lj'k;\\,/nm._`";

/// What macOS says a press of `c` (an unshifted character) typed, with shift held or not.
fn us_chars(c: char, shift: bool) -> String {
    if !shift {
        return c.to_string();
    }
    if c.is_ascii_alphabetic() {
        return c.to_ascii_uppercase().to_string();
    }
    // The shifted character whose key is `c` ('+' for '=').
    "{}+_<>?:\"~|!@#$%^&*()".chars().find(|s| unshift(*s) == c).unwrap_or(c).to_string()
}

#[test]
fn every_default_chord_is_read_back_from_a_us_key_press() {
    // Lointain reads a page's keys before Chromium from macOS's own event (`Chord::from_mac`):
    // each default binding pressed on a US keyboard is the same chord, so it runs the same
    // command it ran through Chromium's key codes.
    let map = Keymap::default();
    for (c, id) in &map.binds {
        let (code, chars) = match c.key {
            Key::Char(ch) => (US.find(ch).unwrap_or_else(|| panic!("{ch} on a US keyboard")) as u16, us_chars(ch, c.shift)),
            named => (MAC_NAMED.iter().find(|(_, k)| *k == named).expect("a named key has a key code").0, String::new()),
        };
        let read = Chord::from_mac(code, &chars, c.flags());
        assert_eq!(read.as_ref(), Some(c), "{} ({id})", c.text());
        assert_eq!(map.lookup(read.as_ref().unwrap()), Some(id.as_str()));
    }
}

#[test]
fn mac_key_presses_read_as_chords() {
    let chord = |s: &str| Some(Chord::parse(s).unwrap());
    // Arrows by key code, whatever private character macOS sends for them.
    assert_eq!(Chord::from_mac(0x7C, "\u{F703}", 128 | 4), chord("ctrl+cmd+right"));
    assert_eq!(Chord::from_mac(0x7B, "\u{F702}", 128 | 4), chord("ctrl+cmd+left"));
    // ⌘← alone is still a chord (the page gets it unless keys.toml binds it).
    assert_eq!(Chord::from_mac(0x7B, "\u{F702}", 128), chord("cmd+left"));
    // Shifted characters read as their key with shift: ⇧⌘T, ⌘+ (⇧⌘=).
    assert_eq!(Chord::from_mac(0x11, "T", 128 | 2), chord("cmd+shift+t"));
    assert_eq!(Chord::from_mac(0x18, "+", 128 | 2), chord("cmd++"));
    // Keypad Enter is Enter.
    assert_eq!(Chord::from_mac(0x4C, "\u{3}", 128), chord("cmd+enter"));
    // A key that types a character keys.toml cannot name is no chord (AZERTY's ⌘&): Chromium's
    // own key code decides it, as before.
    assert_eq!(Chord::from_mac(0x12, "&", 128), None);
    assert_eq!(Chord::from_mac(0x12, "é", 128), None);
    assert_eq!(Chord::from_mac(0x12, "", 128), None);
    // Typing is never a chord; an F-key alone is.
    assert_eq!(Chord::from_mac(0x00, "a", 0), None);
    assert_eq!(Chord::from_mac(0x00, "A", 2), None);
    assert_eq!(Chord::from_mac(0x7B, "\u{F702}", 0), None);
    assert_eq!(Chord::from_mac(0x60, "\u{F708}", 0), Some(Chord::new(Key::F(5))));
}

/// keys.toml may name a command by an earlier build's id, or by both: one command, under today's.
#[test]
fn keys_named_by_an_earlier_id_run_todays_command() {
    let actions: Vec<&str> = crate::commands::Action::ALL.iter().map(|a| a.id()).collect();
    let src = "# mine\n\"folder.archive\" = \"ctrl+shift+a\"\n\"folder.let_go\" = \"ctrl+shift+g\"\n\"space.archived\" = \"ctrl+shift+s\"\n\"folder.archived\" = \"ctrl+shift+s\"\n\"tab.release\" = \"ctrl+shift+r\"\n";
    let km = Keymap::parse(src, &actions).unwrap();
    let run = |k: &str| km.lookup(&Chord::parse(k).unwrap());
    assert_eq!((run("ctrl+shift+a"), run("ctrl+shift+g")), (Some("folder.let_go"), Some("folder.let_go")));
    assert_eq!((run("ctrl+shift+s"), run("ctrl+shift+r")), (Some("shelf.open"), Some("tab.release")));
    assert_eq!(km.chords("folder.archive").len(), 2, "asked by either name");
    assert!(Keymap::parse("\"folder.archive\" = \"ctrl+a\"\n\"space.let_go\" = \"ctrl+a\"\n", &actions).is_err(), "two commands, one chord");
    // Setting it anew leaves one line, whatever name the file used.
    let next = crate::config_edit::set_key_binding(src, "folder.let_go", Some(&["ctrl+shift+l".into()]));
    assert!(next.contains("\"folder.let_go\" = \"ctrl+shift+l\"") && !next.contains("folder.archive\"") && next.starts_with("# mine"), "{next}");
    let none = crate::config_edit::reset_key_bindings(src);
    assert_eq!(Keymap::parse(&none, &actions).unwrap(), Keymap::default(), "{none}");
}

/// A line for a command that was taken away does nothing, and the rest of the file still counts.
#[test]
fn a_key_for_a_command_that_is_gone_is_skipped() {
    let actions: Vec<&str> = crate::commands::Action::ALL.iter().map(|a| a.id()).collect();
    for gone in crate::commands::GONE_IDS {
        let km = Keymap::parse(&format!("\"{gone}\" = \"ctrl+k\"\n\"page.reload\" = \"ctrl+w\"\n"), &actions).unwrap();
        assert_eq!(km.lookup(&Chord::parse("ctrl+k").unwrap()), None);
        assert_eq!(km.lookup(&Chord::parse("ctrl+w").unwrap()), Some("page.reload"));
    }
}

/// A keys.toml that already used one of the keys for keeping and letting go, or gave those
/// commands others, is kept as it is. Page-first follows the command to its new key.
#[test]
fn a_persons_own_keys_win_over_the_keep_and_let_go_defaults() {
    let actions: Vec<&str> = crate::commands::Action::ALL.iter().map(|a| a.id()).collect();
    let run = |km: &Keymap, k: &str| km.lookup(&Chord::parse(k).unwrap()).map(str::to_string);
    let mine = Keymap::parse("\"tab.pin\" = \"cmd+d\"\n\"page.reload\" = \"ctrl+w\"\n\"folder.archive\" = \"cmd+alt+w\"\n\"space.let_go\" = \"\"\n", &actions).unwrap();
    assert_eq!((run(&mine, "cmd+d").as_deref(), run(&mine, "ctrl+w").as_deref()), (Some("tab.pin"), Some("page.reload")));
    assert_eq!((mine.hint("tab.keep"), run(&mine, "cmd+shift+w")), (String::new(), None));
    assert_eq!((run(&mine, "cmd+alt+w").as_deref(), mine.hint("folder.keep").as_str()), (Some("folder.let_go"), "⌃D"));
    assert!(page_first("folder.let_go") && page_first("folder.archive") && !page_first("space.let_go") && !page_first("tab.close"));
}

#[test]
fn the_page_keeps_the_agent_s_key_until_something_waits() {
    let map = Keymap::default();
    let of = |k| map.page_table_for(k).into_iter().filter(|(vk, ..)| *vk == 13).map(|(.., id)| id).collect::<Vec<_>>();
    assert_eq!(of(AgentKey::Page), Vec::<String>::new());
    assert_eq!(of(AgentKey::PageFirst), ["agent.look"]);
    assert_eq!(of(AgentKey::Ours), ["agent.open"]);
    assert!(page_first("agent.look") && !page_first("agent.open"));
}
