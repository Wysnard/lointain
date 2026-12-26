//! Headless integration tests for native 03 Space context menu:
//! - Right-click Space header or Space dot exposes Rename Space, Change colour, and Archive Space…
//!   while preserving existing actions (New kept/regular folder on header, Switch to <Space> on
//!   background Space dot) and never introducing a setup dialog.
//! - Rename Space uses existing inline header editing for active Space and existing command bar
//!   rename scope for background Space without switching active Space/page.
//! - Change colour opens the existing persistent Appearance picker targeting the right-clicked Space
//!   (active or background) without switching active Space/page; palette & custom hex edits persist
//!   to the targeted Space only and never bleed drafts into the active Space's window tint.
//! - Archive and Delete confirm the targeted Space without switching and hide on the last Space.
//! - The private Space's dot has a menu too, and ⇧⌘W lets it go: both ask, then end the session.
//! - Private mode isolation and Escape focus restoration are preserved.

use lointain::appearance;
use lointain::confirm::SpaceConfirm;
use lointain::state::State;
use lointain_core::commands::Action as CoreAction;
use lointain_core::SpaceColor;
use lointain_core::scope::{BarScope, CommandScope};
use rune::{Key, Runtime};

use crate::common::{cmd_shift, main_runtime, press_key, right_click_key};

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

#[test]
fn space_header_menu_exposes_rename_change_colour_folders_and_archive() {
    let mut rt = main_runtime(|_| {}, (1280.0, 1024.0));
    let personal = rt.state.b.active_space;
    let orig_active = rt.state.b.current().active;

    right_click_key(&mut rt, "space-title");
    assert!(rt.state.tab_menu.is_some());
    let labels = visible_texts(&rt);
    assert!(labels.iter().any(|l| l == "Rename Space"), "missing Rename Space: {labels:?}");
    assert!(labels.iter().any(|l| l == "Change colour"), "missing Change colour: {labels:?}");
    assert!(labels.iter().any(|l| l == "New kept folder"), "missing New kept folder: {labels:?}");
    assert!(labels.iter().any(|l| l == "New regular folder"), "missing New regular folder: {labels:?}");
    assert!(labels.iter().any(|l| l == "Let go of Space…"), "missing Archive Space…: {labels:?}");

    // Escape closes the header menu cleanly without switching Space.
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.tab_menu.is_none());
    assert_eq!(rt.state.b.active_space, personal);

    // Click Change colour -> opens existing persistent Appearance picker targeting Personal.
    right_click_key(&mut rt, "space-title");
    let colour_rect = rect_of_text(&rt, "Change colour").expect("Change colour row");
    click_rect(&mut rt, colour_rect);
    assert!(rt.state.tab_menu.is_none());
    assert!(rt.state.appearance_open, "Change colour must open persistent Appearance picker");
    assert_eq!(appearance::target_space(&rt.state), personal);
    assert_eq!(rt.state.b.active_space, personal);
    assert_eq!(rt.state.b.current().active, orig_active);
    let head = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("appearance-space-name"))
        .and_then(|e| e.text);
    assert_eq!(head.as_deref(), Some("Personal colour"));

    // Picking a palette swatch updates Personal persistently and keeps Appearance open.
    let next_hue = if rt.state.b.space(personal).unwrap().hue == 3 { 2 } else { 3 };
    rt.click(&format!("swatch-{next_hue}"));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.appearance_open, "Appearance picker stays open after swatch pick");
    assert_eq!(rt.state.b.space(personal).unwrap().hue, next_hue);
    assert_eq!(rt.state.b.space(personal).unwrap().color, None);

    // Archive Space… opens the dialog directly.
    right_click_key(&mut rt, "space-title");
    let arch_rect = rect_of_text(&rt, "Let go of Space…").expect("Archive Space… row");
    click_rect(&mut rt, arch_rect);
    assert!(rt.state.tab_menu.is_none());
    assert!(!rt.state.bar.open);
    assert!(matches!(rt.state.confirm, Some(SpaceConfirm::Archive { space, .. }) if space == personal));
}

#[test]
fn active_and_background_space_dot_menus_preserve_targeting_without_accidental_switches() {
    let mut rt = main_runtime(|_| {}, (1280.0, 1024.0));
    let personal = rt.state.b.active_space;
    let work = rt.state.b.spaces[1].id;
    let orig_active = rt.state.b.current().active;
    let personal_orig_hue = rt.state.b.space(personal).unwrap().hue;
    let personal_orig_color = rt.state.b.space(personal).unwrap().color.clone();

    // 1. Active Space dot menu: Rename Space, Change colour, Archive Space… (no Switch to).
    right_click_key(&mut rt, &format!("space-{}", personal.0));
    let active_labels = visible_texts(&rt);
    assert!(!active_labels.iter().any(|l| l.starts_with("Switch to ")));
    assert!(active_labels.iter().any(|l| l == "Rename Space"));
    assert!(active_labels.iter().any(|l| l == "Change colour"));
    assert!(active_labels.iter().any(|l| l == "Let go of Space…"));
    assert!(active_labels.iter().any(|l| l == "Delete Space…"));

    // Clicking Rename Space on active dot enters existing inline edit (name only, no setup dialog).
    let rename_rect = rect_of_text(&rt, "Rename Space").expect("Rename Space row");
    click_rect(&mut rt, rename_rect);
    assert_eq!(rt.state.renaming.as_ref().map(|(id, _)| *id), Some(personal));
    assert!(!rt.state.appearance_open);
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.renaming.is_none());

    // 2. Background Space dot menu (Work while Personal stays active).
    right_click_key(&mut rt, &format!("space-{}", work.0));
    assert_eq!(rt.state.b.active_space, personal, "right-clicking Work dot must not switch Space");
    assert_eq!(rt.state.b.current().active, orig_active);
    let bg_labels = visible_texts(&rt);
    assert!(bg_labels.iter().any(|l| l == "Switch to Work"), "missing Switch to Work: {bg_labels:?}");
    assert!(bg_labels.iter().any(|l| l == "Rename Space"));
    assert!(bg_labels.iter().any(|l| l == "Change colour"));
    assert!(bg_labels.iter().any(|l| l == "Let go of Space…"));

    // 3. Change colour on background Space opens persistent Appearance picker for Work WITHOUT switching.
    let colour_rect = rect_of_text(&rt, "Change colour").expect("Change colour row");
    click_rect(&mut rt, colour_rect);
    assert!(rt.state.tab_menu.is_none());
    assert!(rt.state.appearance_open);
    assert_eq!(rt.state.b.active_space, personal, "Change colour on Work must not switch active Space");
    assert_eq!(rt.state.b.current().active, orig_active, "active page must stay untouched");
    assert_eq!(appearance::target_space(&rt.state), work);
    let head = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("appearance-space-name"))
        .and_then(|e| e.text);
    assert_eq!(head.as_deref(), Some("Work colour"));

    // Clicking a palette swatch updates Work's colour only, keeps Appearance open and Personal untouched.
    rt.click("swatch-4");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.appearance_open);
    assert_eq!(rt.state.b.active_space, personal);
    assert_eq!(rt.state.b.space(work).unwrap().hue, 4);
    assert_eq!(rt.state.b.space(work).unwrap().color, None);
    assert_eq!(rt.state.b.space(personal).unwrap().hue, personal_orig_hue);
    assert_eq!(rt.state.b.space(personal).unwrap().color, personal_orig_color);

    // Custom hex picker (#) for background Space previews inside Appearance without tinting Personal,
    // and Apply persists custom hex to Work only while keeping Personal active.
    rt.click("swatch-own");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.appearance.open);
    assert_eq!(rt.state.appearance.space, Some(work));
    rt.state.appearance.picked.typed = rune::TextEdit::new("#3B82F6");
    rt.state.appearance.picked.follow_typed();
    rt.frame(1.0 / 60.0);
    assert_eq!(
        appearance::preview_colour(&rt.state),
        None,
        "background Space custom draft must not tint active Personal Space"
    );
    rt.click("appearance-apply");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.appearance_open, "Apply keeps Appearance panel open");
    assert!(!rt.state.appearance.open);
    assert_eq!(rt.state.b.active_space, personal);
    assert_eq!(rt.state.b.space(work).unwrap().color.as_deref(), Some("#3B82F6"));
    assert_eq!(rt.state.b.space(personal).unwrap().color, personal_orig_color);

    // Escape closes Appearance and resets background target so Palette button edits Personal again.
    press_key(&mut rt, Key::Escape);
    assert!(!rt.state.appearance_open);
    assert_eq!(rt.state.appearance_space, None);
    rt.update(|s, tx| s.run(CoreAction::Appearance, tx));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.appearance_open);
    assert_eq!(appearance::target_space(&rt.state), personal);
    press_key(&mut rt, Key::Escape);

    // 4. Archive Space… on background Space dispatches confirmation for Work without switching.
    right_click_key(&mut rt, &format!("space-{}", work.0));
    let arch_rect = rect_of_text(&rt, "Let go of Space…").expect("Archive Space… row");
    click_rect(&mut rt, arch_rect);
    assert_eq!(rt.state.b.active_space, personal);
    assert_eq!(rt.state.b.current().active, orig_active);
    assert!(!rt.state.bar.open);
    assert!(matches!(rt.state.confirm, Some(SpaceConfirm::Archive { space, .. }) if space == work));
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.confirm.is_none());
    rt.frame(1.0 / 60.0);

    // 5. Switch to Work switches cleanly.
    right_click_key(&mut rt, &format!("space-{}", work.0));
    let switch_rect = rect_of_text(&rt, "Switch to Work").expect("Switch to Work row");
    click_rect(&mut rt, switch_rect);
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

    // Header menu still has Rename Space + Change colour + folder actions, but hides Archive Space….
    right_click_key(&mut rt, "space-title");
    let header_labels = visible_texts(&rt);
    assert!(header_labels.iter().any(|l| l == "Rename Space"));
    assert!(header_labels.iter().any(|l| l == "Change colour"));
    assert!(!header_labels.iter().any(|l| l == "Let go of Space…"));
    assert!(!header_labels.iter().any(|l| l == "Delete Space…"));
    press_key(&mut rt, Key::Escape);

    // Active dot menu still has Rename Space + Change colour, but hides Archive Space….
    right_click_key(&mut rt, &format!("space-{}", personal.0));
    let dot_labels = visible_texts(&rt);
    assert!(dot_labels.iter().any(|l| l == "Rename Space"));
    assert!(dot_labels.iter().any(|l| l == "Change colour"));
    assert!(!dot_labels.iter().any(|l| l == "Let go of Space…"));
    assert!(!dot_labels.iter().any(|l| l == "Delete Space…"));
    press_key(&mut rt, Key::Escape);

    // Private mode: another Space's dot only offers the way to it, and Change colour for Private is refused.
    rt.update(|s, _| {
        let (priv_id, _) = s.b.open_private("Private");
        let _ = s.b.set_color(personal, SpaceColor::Palette(2));
        let _ = s.b.switch_space(priv_id);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.in_private());
    rt.update(|s, tx| s.open_appearance_for(personal, tx));
    assert!(!rt.state.appearance_open, "Private mode must block normal Space appearance open");
    right_click_key(&mut rt, &format!("space-{}", personal.0));
    let rows = visible_texts(&rt);
    for no in ["Rename Space", "Change colour", "Shelf", "Let go of Space…", "Delete Space…", "End Private…"] {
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
    for from in ["key", "dot", "title", "dot in another Space"] {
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
                right_click_key(rt, &if from == "title" { "space-title".to_owned() } else { format!("space-{}", private.0) });
                assert_eq!(rect_of_text(rt, "Switch to Private").is_some(), away, "{from}");
                assert_eq!(rect_of_text(rt, "⇧⌘W").is_some(), !away, "{from}: the key acts on the Space on screen");
                for normal_only in ["Rename Space", "Change colour", "Let go of Space…", "Shelf", "Delete Space…"] {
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
