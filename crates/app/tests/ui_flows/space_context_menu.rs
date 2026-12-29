//! The one menu of a Space (`tab_menu.rs`):
//! - It opens from the Space's name, from its dot at the foot, and from the strip over the page
//!   while the sidebar is hidden: rename, colour, logins, the shelf, let go and delete.
//! - A click on the name opens it at once, and a double click still renames.
//! - The keys reach all of it, the swatches and the colour picker too.
//! - A Space in the background is changed without switching to it, and its colour being tried does
//!   not tint the window.
//! - The last Space can't be let go or deleted. The private Space's menu has one way out, and ⇧⌘W
//!   lets it go: both ask, then end the session.

use lointain::appearance;
use lointain::confirm::SpaceConfirm;
use lointain::state::State;
use lointain::tab_menu::MenuTarget;
use lointain_core::{SpaceColor, SpaceId};
use lointain_core::scope::{BarScope, CommandScope};
use rune::{Key, Runtime};

use crate::common::{a_while_later, cmd_shift, main_runtime, press_key, right_click_key};

fn rect_of_text(rt: &Runtime<State>, label: &str) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.text.as_deref() == Some(label))
        .map(|e| e.rect)
}

fn click_rect(rt: &mut Runtime<State>, r: [f32; 4]) {
    let x = r[0] + r[2] * 0.5;
    let y = r[1] + r[3] * 0.5;
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

fn visible_texts(rt: &Runtime<State>) -> Vec<String> {
    rt.elements().into_iter().filter(|e| !e.exiting).filter_map(|e| e.text).collect()
}

/// The way to the shelf for someone who does not know the command: a click in the Space's menu, for
/// the last Space too (its folders go there), with no count. Never in private browsing.
#[test]
fn the_space_menu_opens_the_shelf() {
    let on_shelf = |rt: &Runtime<State>| rt.state.bar.open && rt.state.bar.scope == Some(BarScope::Command(CommandScope::Shelf));
    for spaces in [2, 1] {
        let mut rt = main_runtime(
            |s| {
                while s.b.spaces.len() > spaces {
                    let last = s.b.spaces.last().unwrap().id;
                    s.b.close_space(last).unwrap(); // sweep: allow, test set-up
                }
            },
            (1280.0, 1024.0),
        );
        right_click_key(&mut rt, "space-title");
        let row = rect_of_text(&rt, "Shelf").expect("a Shelf row, and nothing else on it");
        assert_eq!(rect_of_text(&rt, "Let go of Space…").is_some(), spaces == 2);
        assert_eq!(rect_of_text(&rt, "⇧⌘W").is_some(), spaces == 2, "its key, on the Space on screen");
        click_rect(&mut rt, row);
        assert!(rt.state.tab_menu.is_none() && on_shelf(&rt), "{spaces} Spaces");
    }
    let mut rt = main_runtime(|s| s.open_private(), (1280.0, 1024.0));
    right_click_key(&mut rt, "space-title");
    assert!(rect_of_text(&rt, "Shelf").is_none());
}

fn menu_space(rt: &Runtime<State>) -> Option<SpaceId> {
    match rt.state.tab_menu.as_ref()?.target {
        MenuTarget::Space(id) => Some(id),
        _ => None,
    }
}

fn rect_of(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).map(|e| e.rect)
}

fn click(rt: &mut Runtime<State>, key: &str) {
    a_while_later(rt);
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("no {key}"));
    click_rect(rt, r);
}

#[test]
fn a_click_on_the_name_opens_everything_to_do_with_the_space() {
    let mut rt = main_runtime(|_| {}, (1280.0, 860.0));
    let personal = rt.state.b.active_space;
    let page = rt.state.b.current().active;
    let rows = ["Rename Space", "Colour", "Logins", "Shelf", "Let go of Space…", "Delete Space…"];
    click(&mut rt, "space-name");
    assert_eq!(menu_space(&rt), Some(personal));
    let tops: Vec<f32> = rows.iter().map(|r| rect_of_text(&rt, r).unwrap_or_else(|| panic!("no {r}"))[1]).collect();
    assert!(tops.is_sorted(), "in this order: {tops:?}");
    assert!(rect_of(&rt, "tab-menu").unwrap()[1] >= rect_of(&rt, "space-name").unwrap()[1] + 22.0, "under the name, which stays in sight");
    press_key(&mut rt, Key::Escape);

    // A right click on the name or on the dot opens the same.
    let dot = format!("space-{}", personal.0);
    for key in ["space-name", &dot] {
        right_click_key(&mut rt, key);
        assert_eq!(menu_space(&rt), Some(personal), "{key}");
        let labels = visible_texts(&rt);
        assert!(rows.iter().all(|r| labels.iter().any(|l| l == r)), "{key}: {labels:?}");
        press_key(&mut rt, Key::Escape);
        assert!(rt.state.tab_menu.is_none());
    }

    // A swatch colours the Space and leaves the menu open; Reset asks first.
    click(&mut rt, "space-name");
    click(&mut rt, "swatch-3");
    assert_eq!((rt.state.b.current().hue, menu_space(&rt)), (3, Some(personal)));
    click(&mut rt, "space-logins-reset");
    assert!(rt.state.tab_menu.is_none());
    assert!(matches!(rt.state.confirm, Some(SpaceConfirm::SignOut { space, .. }) if space == personal));
    press_key(&mut rt, Key::Escape);
    assert_eq!((rt.state.b.active_space, rt.state.b.current().active), (personal, page));
}

/// The first click opens the menu without waiting to see whether a second one comes. The second
/// lands on the menu's layer, which is over the name by then.
#[test]
fn a_double_click_on_the_name_still_renames() {
    let mut rt = main_runtime(|_| {}, (1280.0, 860.0));
    let personal = rt.state.b.active_space;
    click(&mut rt, "space-name");
    assert_eq!(menu_space(&rt), Some(personal), "at once");
    let r = rect_of(&rt, "space-name").unwrap();
    click_rect(&mut rt, r);
    assert!(rt.state.tab_menu.is_none());
    assert_eq!(rt.state.renaming.as_ref().map(|(id, _)| *id), Some(personal));
    // The field keeps the keys: what is typed takes the old name's place.
    for c in ["H", "o", "m", "e"] {
        press_key(&mut rt, Key::Text(c.into()));
        a_while_later(&mut rt);
    }
    assert_eq!(rt.state.renaming.as_ref().map(|(_, ed)| ed.text.as_str()), Some("Home"));
    press_key(&mut rt, Key::Escape);

    // A second click after a while only closes it.
    click(&mut rt, "space-name");
    a_while_later(&mut rt);
    click_rect(&mut rt, r);
    assert!(rt.state.tab_menu.is_none() && rt.state.renaming.is_none());
}

#[test]
fn the_keys_reach_all_of_the_menu() {
    let mut rt = main_runtime(|_| {}, (1280.0, 860.0));
    let personal = rt.state.b.active_space;
    let hue = |rt: &Runtime<State>| rt.state.b.current().hue;
    let open = |rt: &mut Runtime<State>, key: Key| {
        rt.update(|_, tx| tx.focus("space-name", true));
        rt.frame(1.0 / 60.0);
        press_key(rt, key);
        assert_eq!(menu_space(rt), Some(personal));
    };
    // Return twice renames, as Return alone used to; F2 still does at once.
    open(&mut rt, Key::Enter);
    press_key(&mut rt, Key::Enter);
    assert!(rt.state.renaming.is_some());
    press_key(&mut rt, Key::Escape);
    rt.update(|_, tx| tx.focus("space-name", true));
    rt.frame(1.0 / 60.0);
    press_key(&mut rt, Key::Function(2));
    assert!(rt.state.renaming.is_some());
    press_key(&mut rt, Key::Escape);

    // Down to the colours, along them from the one it has, and Return picks. Grey is first, then Blue.
    open(&mut rt, Key::Text(" ".into()));
    assert_eq!(hue(&rt), 6);
    press_key(&mut rt, Key::Down);
    press_key(&mut rt, Key::Right);
    assert_eq!(hue(&rt), 6, "going along them changes nothing");
    press_key(&mut rt, Key::Enter);
    assert_eq!((hue(&rt), menu_space(&rt)), (0, Some(personal)));
    // Left past the first is the last, which opens the picker. The keys are the picker's until Escape.
    press_key(&mut rt, Key::Left);
    press_key(&mut rt, Key::Left);
    press_key(&mut rt, Key::Enter);
    assert!(rt.state.appearance.open);
    let was = rt.state.appearance.picked.hex().to_string();
    for _ in 0..5 {
        press_key(&mut rt, Key::Left);
    }
    assert_ne!(rt.state.appearance.picked.hex(), was, "its square has them");
    press_key(&mut rt, Key::Escape);
    assert!(!rt.state.appearance.open && menu_space(&rt).is_some());
    assert_eq!((hue(&rt), rt.state.b.current().color.clone()), (0, None), "what was tried is forgotten");
    // On to the logins, whose Return asks.
    press_key(&mut rt, Key::Down);
    press_key(&mut rt, Key::Enter);
    assert!(matches!(rt.state.confirm, Some(SpaceConfirm::SignOut { space, .. }) if space == personal));
    press_key(&mut rt, Key::Escape);

    // Escape gives the keys back to the name.
    open(&mut rt, Key::Enter);
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.tab_menu.is_none());
    press_key(&mut rt, Key::Enter);
    assert_eq!(menu_space(&rt), Some(personal), "Return opens it again");
}

/// Hidden, the sidebar leaves the Space's name in the strip, however narrow the window and long the
/// name. It opens the same menu, and the sidebar stays hidden.
#[test]
fn the_strip_says_the_space_and_opens_its_menu() {
    for (size, name) in [((1320.0, 860.0), "Work"), ((520.0, 480.0), "Work"), ((520.0, 480.0), "Everything about the house"), ((720.0, 480.0), "Everything about the house")] {
        let mut rt = main_runtime(
            |s| {
                let work = s.b.spaces[1].id;
                s.b.rename_space(work, name).unwrap();
                s.switch_space(work);
                s.sidebar = false;
                s.sidebar_shown = 0.0;
            },
            size,
        );
        let work = rt.state.b.active_space;
        let at = rect_of(&rt, "strip-space").unwrap_or_else(|| panic!("{size:?}: no Space in the strip"));
        assert!(rt.elements().iter().any(|e| e.path.contains("/strip-space/") && e.text.as_deref() == Some(name)), "{size:?}");
        let middle = rect_of(&rt, "strip-middle").unwrap();
        assert!(at[2] > 40.0 && at[0] + at[2] <= middle[0] + 0.5, "{size:?} {name}: {at:?} over the address {middle:?}");
        for right in [false, true] {
            if right { right_click_key(&mut rt, "strip-space") } else { click(&mut rt, "strip-space") }
            for _ in 0..30 {
                rt.frame(1.0 / 60.0);
            }
            assert_eq!(menu_space(&rt), Some(work), "{size:?}: it stays open");
            assert!(!rt.state.sidebar && !rt.state.peek.is_visible());
            press_key(&mut rt, Key::Escape);
            assert!(rt.state.tab_menu.is_none());
        }
    }
    let rt = main_runtime(
        |s| {
            s.open_private();
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        },
        (1320.0, 860.0),
    );
    assert!(rect_of(&rt, "strip-space").is_none(), "the private badge says it there");
}

/// All of the menu is inside the window, or can be scrolled to, wherever it opens from.
#[test]
fn the_menu_stays_in_the_window() {
    for side in ["left", "right"] {
        for size in [(1320.0, 860.0), (720.0, 480.0)] {
            for from_dot in [false, true] {
                for picker in [false, true] {
                    let mut rt = main_runtime(|s| { let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str(side.into())); }, size);
                    let id = rt.state.b.active_space;
                    right_click_key(&mut rt, &if from_dot { format!("space-{}", id.0) } else { "space-name".to_owned() });
                    if picker {
                        click(&mut rt, "swatch-own");
                        assert!(rt.state.appearance.open);
                    }
                    let what = format!("{side} {size:?} dot {from_dot} picker {picker}");
                    let [x, y, w, h] = rect_of(&rt, "tab-menu").unwrap();
                    assert!(x >= 7.5 && y >= 7.5 && x + w <= size.0 - 7.5 && y + h <= size.1 - 7.5, "{what}: {:?}", [x, y, w, h]);
                    for e in rt.elements().iter().filter(|e| e.path.contains("/tab-menu/") && !e.exiting) {
                        assert!(e.rect[0] >= x - 0.5 && e.rect[0] + e.rect[2] <= x + w + 0.5, "{what}: {} {:?}", e.path, e.rect);
                    }
                }
            }
        }
    }
}

#[test]
fn a_dots_menu_changes_its_space_without_switching_to_it() {
    let mut rt = main_runtime(|_| {}, (1280.0, 860.0));
    let personal = rt.state.b.active_space;
    let work = rt.state.b.spaces[1].id;
    let page = rt.state.b.current().active;
    let own = |rt: &Runtime<State>, id| rt.state.b.space(id).map(|sp| (sp.hue, sp.color.clone())).unwrap();
    let before = own(&rt, personal);
    let dot = format!("space-{}", work.0);

    right_click_key(&mut rt, &format!("space-{}", personal.0));
    assert!(!visible_texts(&rt).iter().any(|l| l.starts_with("Switch to ")), "it is here already");
    press_key(&mut rt, Key::Escape);

    right_click_key(&mut rt, &dot);
    assert_eq!(menu_space(&rt), Some(work));
    assert!(rect_of_text(&rt, "Switch to Work").is_some());
    assert!(rect_of_text(&rt, "⇧⌘W").is_none(), "the key acts on the Space on screen");
    click(&mut rt, "swatch-4");
    assert_eq!(own(&rt, work), (4, None));

    // The picker previews inside the menu, and does not tint Personal's window.
    click(&mut rt, "swatch-own");
    assert_eq!(rt.state.appearance.space, Some(work));
    rt.state.appearance.picked.typed = rune::TextEdit::new("#3B82F6");
    rt.state.appearance.picked.follow_typed();
    rt.frame(1.0 / 60.0);
    assert_eq!(appearance::preview_colour(&rt.state), None);
    rt.click("appearance-apply");
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.appearance.open && menu_space(&rt) == Some(work), "Apply closes the picker only");
    assert_eq!(own(&rt, work).1.as_deref(), Some("#3B82F6"));
    assert_eq!(own(&rt, personal), before);

    let row = rect_of_text(&rt, "Let go of Space…").unwrap();
    click_rect(&mut rt, row);
    assert!(matches!(rt.state.confirm, Some(SpaceConfirm::Archive { space, .. }) if space == work));
    press_key(&mut rt, Key::Escape);
    assert_eq!((rt.state.b.active_space, rt.state.b.current().active), (personal, page));

    right_click_key(&mut rt, &dot);
    let row = rect_of_text(&rt, "Switch to Work").unwrap();
    click_rect(&mut rt, row);
    assert_eq!(rt.state.b.active_space, work);
}

#[test]
fn delete_confirms_the_right_clicked_space_and_keeps_the_current_page() {
    let mut rt = main_runtime(|_| {}, (720.0, 480.0));
    let personal = rt.state.b.active_space;
    let page = rt.state.b.current().active;
    let work = rt.state.b.spaces[1].id;
    for (key, target) in [("space-title".to_owned(), personal), (format!("space-{}", work.0), work)] {
        right_click_key(&mut rt, &key);
        let delete = rect_of_text(&rt, "Delete Space…").expect("Delete Space row");
        assert!(delete[1] > rect_of_text(&rt, "Let go of Space…").unwrap()[1]);
        click_rect(&mut rt, delete);
        assert!(rt.state.tab_menu.is_none() && !rt.state.bar.open);
        assert!(matches!(rt.state.confirm, Some(SpaceConfirm::DeleteSpace { space, .. }) if space == target));
        assert_eq!(rt.state.b.active_space, personal);
        assert!(rt.state.b.space(target).is_some());
        if target == personal {
            press_key(&mut rt, Key::Escape);
            assert!(rt.state.confirm.is_none());
        }
    }
    rt.click("confirm-primary");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.space(work).is_none());
    assert_eq!(rt.state.b.active_space, personal);
    assert_eq!(rt.state.b.current().active, page);
}

#[test]
fn last_normal_space_hides_archive_and_delete_and_private_stays_isolated() {
    let mut rt = main_runtime(
        |s| {
            let others: Vec<_> = s.b.spaces.iter().skip(1).filter(|sp| !sp.private).map(|sp| sp.id).collect();
            for id in others {
                s.history_ui.fixed_clock = Some((1_797_130_000, 0));
                let _ = s.b.archive_space(id, 1_797_125_100);
            }
        },
        (1280.0, 1024.0),
    );
    let personal = rt.state.b.active_space;
    assert!(!rt.state.b.can_archive_normal());

    for key in ["space-name".to_owned(), format!("space-{}", personal.0)] {
        right_click_key(&mut rt, &key);
        let labels = visible_texts(&rt);
        for (row, there) in [("Rename Space", true), ("Colour", true), ("Logins", true), ("Shelf", true), ("Let go of Space…", false), ("Delete Space…", false)] {
            assert_eq!(labels.iter().any(|l| l == row), there, "{key}: {row}");
        }
        press_key(&mut rt, Key::Escape);
    }

    // Private mode: another Space's dot only offers the way to it.
    rt.update(|s, _| {
        let (priv_id, _) = s.b.open_private("Private");
        let _ = s.b.set_color(personal, SpaceColor::Palette(2));
        let _ = s.b.switch_space(priv_id);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.in_private());
    right_click_key(&mut rt, &format!("space-{}", personal.0));
    let rows = visible_texts(&rt);
    for no in ["Rename Space", "Colour", "Logins", "Shelf", "Let go of Space…", "Delete Space…", "End Private…"] {
        assert!(!rows.iter().any(|l| l == no), "{no} from private browsing: {rows:?}");
    }
    let go = rect_of_text(&rt, "Switch to Personal").expect("the way to it");
    click_rect(&mut rt, go);
    assert_eq!(rt.state.b.active_space, personal);
    assert!(rt.state.b.private_space().is_some(), "stepping out keeps the session");
}

/// The private Space is a Space: ⇧⌘W asks to let it go, and so does a right click on its dot or
/// its title, from inside it or from another Space. Letting it go ends the session.
#[test]
fn the_private_space_is_let_go_like_any_other() {
    for from in ["key", "dot", "title", "a click on its name", "dot in another Space"] {
        let mut rt = main_runtime(|_| {}, (1280.0, 1024.0));
        let personal = rt.state.b.active_space;
        let normal = rt.state.b.normal_space_count();
        rt.update(|s, _| {
            let (private, _) = s.b.open_private("Private");
            s.b.new_tab(private, "https://private.example/one").unwrap();
        });
        let private = rt.state.b.private_space().unwrap();
        let away = from == "dot in another Space";
        if away {
            rt.update(|s, _| s.switch_space(personal));
        }
        rt.frame(1.0 / 60.0);
        let here = rt.state.b.active_space;
        let ask = |rt: &mut Runtime<State>| {
            if from == "key" {
                rt.key(cmd_shift('w'));
                rt.frame(1.0 / 60.0);
            } else {
                if from == "a click on its name" {
                    click(rt, "private-name");
                } else {
                    right_click_key(rt, &if from == "title" { "space-title".to_owned() } else { format!("space-{}", private.0) });
                }
                assert_eq!(rect_of_text(rt, "Switch to Private").is_some(), away, "{from}");
                assert_eq!(rect_of_text(rt, "⇧⌘W").is_some(), !away, "{from}: the key acts on the Space on screen");
                for normal_only in ["Rename Space", "Colour", "Logins", "Let go of Space…", "Shelf", "Delete Space…"] {
                    assert!(rect_of_text(rt, normal_only).is_none(), "{from}: {normal_only}");
                }
                let end = rect_of_text(rt, "End Private…").expect("the way out");
                click_rect(rt, end);
            }
            assert!(matches!(rt.state.confirm, Some(SpaceConfirm::EndPrivate { .. })), "{from}: it asks");
        };
        ask(&mut rt);
        press_key(&mut rt, Key::Escape);
        assert!(rt.state.confirm.is_none() && rt.state.b.private_space() == Some(private), "{from}: Escape keeps it");
        assert_eq!(rt.state.b.active_space, here);
        ask(&mut rt);
        rt.click("confirm-primary");
        rt.frame(1.0 / 60.0);
        assert!(rt.state.b.private_space().is_none(), "{from}");
        assert_eq!(rt.state.b.active_space, personal, "{from}");
        assert_eq!(rt.state.b.normal_space_count(), normal, "{from}: no other Space goes");
    }
}

#[test]
fn the_private_dots_menu_switches_to_it_and_an_empty_session_ends_unasked() {
    let mut rt = main_runtime(|_| {}, (1280.0, 1024.0));
    let personal = rt.state.b.active_space;
    rt.update(|s, _| {
        s.b.open_private("Private");
        s.switch_space(personal);
    });
    rt.frame(1.0 / 60.0);
    let private = rt.state.b.private_space().unwrap();
    right_click_key(&mut rt, &format!("space-{}", private.0));
    let go = rect_of_text(&rt, "Switch to Private").unwrap();
    click_rect(&mut rt, go);
    assert_eq!(rt.state.b.active_space, private);
    rt.key(cmd_shift('w'));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm.is_none() && rt.state.b.private_space().is_none());
    assert_eq!(rt.state.b.active_space, personal);
}

/// Deleting a Space via either the confirmation dialog or IPC must clean up every per-tab map
/// and send `CloseTab` only for tabs that actually have a live Chromium page.
#[test]
fn deleting_a_space_by_dialog_or_ipc_cleans_all_per_tab_state() {
    use lointain_core::cli::IpcRequest;
    use lointain_engine::Command;

    for route in ["dialog", "ipc"] {
        let (engine, replay) = lointain_engine::seam::Replay::shared(vec![]);
        let mut b = lointain_core::Browser::first_run(&["Personal".into(), "Work".into()]);
        let work = b.spaces[1].id;
        let live_id = b.new_tab(work, "https://work.example/live").unwrap();
        let asleep_id = b.new_tab(work, "https://work.example/asleep").unwrap();
        let native_id = b.new_tab(work, lointain_core::url::SETTINGS_URL).unwrap();
        b.switch_space(b.spaces[0].id).unwrap();

        let mut st = State::with(
            std::path::PathBuf::from("/nonexistent"),
            lointain_core::config::Config::default(),
            lointain_core::theme::Theme::default_theme(),
            b,
            vec![],
            Default::default(),
            engine,
        );
        st.engine_live = true;
        st.bar_inline = true;
        // Seed full per-tab runtime state on `live_id`.
        st.created.insert(live_id);
        st.page_jars.insert(live_id, st.b.tab_jar(live_id));
        st.nav.insert(live_id, lointain::state::Nav { back: true, forward: true });
        st.favicons.insert(live_id, rune::Pixels::from_rgba(1, 1, vec![1, 2, 3, 255]));
        st.favicon_origin.insert(live_id, "https://work.example".into());
        st.secure.insert(live_id, true);
        st.recovery.insert(live_id, lointain::recovery::RecoveryState::crashed("https://work.example/live"));
        st.pending.insert(live_id, "https://work.example/next".into());
        st.zoom.insert(live_id, lointain::zoom::ZoomLevel { percent: 150, can_in: true, can_out: true });
        st.audio.seed_playing(live_id);
        st.audio.seed_muted(live_id);
        st.sleep.toggle_keep_awake(live_id);
        st.hover_preview.seed_thumbnail(
            live_id,
            "https://work.example/live",
            rune::Pixels::from_rgba(1, 1, vec![0; 4]),
            4,
        );

        lointain::INITIAL.with(|i| *i.borrow_mut() = Some(st));
        let mut rt = rune::App::new(lointain::spec()).headless_runtime((1280.0, 1024.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);

        if route == "dialog" {
            rt.update(|s, tx| { s.open_delete_space_popup(work, None, tx); });
            rt.frame(1.0 / 60.0);
            rt.click("confirm-primary");
            rt.frame(1.0 / 60.0);
        } else {
            rt.update(|s, tx| {
                let (resp, _) = lointain::ipc::handle_sync_request(s, tx, IpcRequest::SpaceDelete { target: "Work".into() });
                assert!(resp.ok, "IPC SpaceDelete failed: {:?}", resp.error);
            });
            rt.frame(1.0 / 60.0);
        }

        let closed_cmds: Vec<u64> = replay
            .borrow()
            .sent
            .iter()
            .filter_map(|c| match c {
                Command::CloseTab(k) => Some(*k),
                _ => None,
            })
            .collect();
        assert_eq!(closed_cmds, vec![live_id.0], "{route}: CloseTab only for live web tabs, not asleep/native");

        let s = &rt.state;
        for id in [live_id, asleep_id, native_id] {
            assert!(!s.created.contains(&id), "{route}: created leaked {id:?}");
            assert!(!s.page_jars.contains_key(&id), "{route}: page_jars leaked {id:?}");
            assert!(!s.nav.contains_key(&id), "{route}: nav leaked {id:?}");
            assert!(!s.favicons.contains_key(&id), "{route}: favicons leaked {id:?}");
            assert!(!s.favicon_origin.contains_key(&id), "{route}: favicon_origin leaked {id:?}");
            assert!(!s.secure.contains_key(&id), "{route}: secure leaked {id:?}");
            assert!(!s.recovery.contains_key(&id), "{route}: recovery leaked {id:?}");
            assert!(!s.pending.contains_key(&id), "{route}: pending leaked {id:?}");
            assert!(!s.zoom.contains_key(&id), "{route}: zoom leaked {id:?}");
            assert!(!s.audio.is_playing(id), "{route}: audio.playing leaked {id:?}");
            assert!(!s.audio.is_tab_muted(id), "{route}: audio.tab_muted leaked {id:?}");
            assert!(!s.sleep.is_kept_awake(id), "{route}: sleep leaked {id:?}");
        }
        assert!(s.hover_preview.cache.is_empty(), "{route}: hover_preview cache leaked");
    }
}
