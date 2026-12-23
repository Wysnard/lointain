//! The keys in the sidebar (`crates/app/src/sidebar_keys.rs`): where they start, what each does to
//! a row, and that no letter lands anywhere else, however the sidebar loses them.

use std::cell::RefCell;
use std::rc::Rc;

use lointain::sidebar_keys::{Row, rows};
use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::{Browser, FolderId, Section, TabId, TabKind};
use lointain_engine::seam::{Replay, Step, World};
use lointain_engine::{Command, Event};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

use crate::common::{click_point, cmd, has_key, info_of, press, rect_of, texts_in};

struct Demo {
    rt: Runtime<State>,
    replay: Rc<RefCell<Replay>>,
    pin: TabId,
    kept: TabId,
    folder: FolderId,
    in_folder: Vec<TabId>,
    loose: Vec<TabId>,
}

/// A pinned tab, a kept link, a regular folder of two and three loose tabs, the first of which is
/// on screen with its page holding the keys.
fn demo() -> Demo {
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    let name = std::thread::current().name().unwrap_or("keys").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-sidebar-keys-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(dir, Config::default(), Theme::default_theme(), Browser::first_run(&Config::default().spaces), vec![], Default::default(), engine);
    s.set_keymap(Default::default());
    s.bar_inline = true;
    let sp = s.b.active_space;
    let mut open = |title: &str| {
        let id = s.b.new_tab(sp, &format!("https://{title}.example/")).unwrap();
        let t = s.b.tab_mut(id).unwrap();
        t.title = title.into();
        t.loading = false;
        s.created.insert(id);
        id
    };
    let ids: Vec<TabId> = ["pin", "kept", "one", "two", "a", "b", "c"].into_iter().map(&mut open).collect();
    s.b.pin(ids[0]).unwrap();
    s.b.keep_tab(ids[1]).unwrap();
    let folder = s.b.create_folder(sp, "Trip", Section::Regular, &ids[2..4]).unwrap();
    let loose = s.b.current().tabs.clone();
    s.b.select_tab(loose[0]).unwrap();
    replay.borrow_mut().world = World { key_page: Some(loose[0].0), ..World::default() };
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    Demo { rt, replay, pin: ids[0], kept: ids[1], folder, in_folder: ids[2..4].to_vec(), loose }
}

impl Demo {
    /// ⌥⌘S as the page hands it over, and as the window's own keymap reads it.
    fn enter(&mut self) {
        self.replay.borrow_mut().deliver(Event::Shortcut("sidebar.focus".into()));
        self.replay.borrow_mut().world.key_page = None;
        self.frames();
    }
    fn frames(&mut self) {
        for _ in 0..4 {
            self.rt.frame(1.0 / 60.0);
        }
    }
    fn letter(&mut self, c: &str) {
        press(&mut self.rt, Key::Text(c.into()));
        self.frames();
    }
    fn key(&mut self, k: Key) {
        press(&mut self.rt, k);
        self.frames();
    }
    fn row(&self) -> Option<Row> {
        self.rt.state.sidebar_keys.row()
    }
    fn kind(&self, t: TabId) -> Option<TabKind> {
        self.rt.state.b.current().tab_kind(t)
    }
    fn focused(&self) -> Option<String> {
        self.rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
    }
    fn sent(&self, c: Command) -> usize {
        self.replay.borrow().sent.iter().filter(|x| **x == c).count()
    }
    fn toast(&self) -> String {
        self.rt.state.visible_toast().map(|t| t.message.clone()).unwrap_or_default()
    }
}

#[test]
fn the_keys_start_on_the_current_tab_and_walk_every_row_as_drawn() {
    let mut d = demo();
    d.enter();
    assert_eq!(d.row(), Some(Row::Tab(d.loose[0])));
    assert_eq!(d.sent(Command::FocusUi), 1, "the browser window takes the keys from the page");
    // The row has the real focus, so VoiceOver reads it: a tab, by its title.
    let key = format!("tab-{}", d.loose[0].0);
    assert_eq!(d.focused().as_deref(), Some(key.as_str()));
    let info = info_of(&d.rt, &key).unwrap();
    assert_eq!(info.label.as_deref(), Some(d.rt.state.b.tab(d.loose[0]).unwrap().title.as_str()));
    assert_eq!(texts_in(&d.rt, "sidebar-keys"), ["↑↓", "Move", "↵", "Open", "esc", "Page", "K", "Keep", "L", "Close"].map(String::from));
    assert!(!has_key(&d.rt, "spaces"), "the key list stands in the Spaces' place");

    let all = rows(&d.rt.state);
    let want = [vec![Row::Tab(d.pin), Row::Tab(d.kept), Row::Folder(d.folder)], d.in_folder.iter().chain(&d.loose).map(|t| Row::Tab(*t)).collect()].concat();
    assert_eq!(all, want);
    // In the order they are drawn, top to bottom.
    let y = |r: &Row| rect_of(&d.rt, &match r { Row::Folder(f) => format!("folder-{}", f.0), Row::Tab(t) if *t == d.pin => format!("pin-{}", t.0), Row::Tab(t) => format!("tab-{}", t.0), Row::Answer(f, ..) | Row::Button(f, _) | Row::Act(f, _) => format!("folder-run-{}", f.0) }).unwrap()[1];
    assert!(all.windows(2).all(|w| y(&w[0]) < y(&w[1])));

    d.key(Key::Home);
    for (i, r) in all.iter().enumerate() {
        assert_eq!(d.row(), Some(*r), "stop {i}");
        d.key(Key::Down);
    }
    assert_eq!(d.row(), all.last().copied(), "the last row holds");
    d.key(Key::Up);
    assert_eq!(d.row(), Some(all[all.len() - 2]));
    assert_eq!(d.rt.state.b.current().active, Some(d.loose[0]), "moving opens nothing");
}

#[test]
fn escape_gives_the_keys_back_to_the_page_and_the_same_key_does_too() {
    for again in [false, true] {
        let mut d = demo();
        d.enter();
        let before = d.sent(Command::FocusPage(d.loose[0].0));
        if again {
            d.rt.key(KeyEvent { key: Key::Command('s'), mods: Mods { cmd: true, alt: true, ..Default::default() } });
            d.frames();
        } else {
            d.key(Key::Escape);
        }
        assert_eq!(d.row(), None);
        assert_eq!(d.sent(Command::FocusPage(d.loose[0].0)), before + 1);
        assert_eq!(d.focused(), None, "no row keeps the focus");
        assert!(has_key(&d.rt, "spaces"));
        d.letter("l");
        assert!(d.rt.state.b.tab(d.loose[0]).is_some(), "L means nothing any more");
    }
}

/// From a field of Lointain's own the keys come back to that field, not to a page.
#[test]
fn escape_gives_the_keys_back_to_a_settings_field() {
    let mut d = demo();
    d.replay.borrow_mut().world.key_page = None;
    d.rt.update(|s, tx| s.run(lointain_core::commands::Action::Settings, tx));
    d.frames();
    assert_eq!(d.focused().as_deref(), Some("settings-search"));
    d.rt.key(KeyEvent { key: Key::Command('s'), mods: Mods { cmd: true, alt: true, ..Default::default() } });
    d.frames();
    assert!(d.row().is_some());
    d.letter("k");
    assert_eq!(d.kind(d.rt.state.b.current().active.unwrap()), Some(TabKind::Kept), "K kept the Settings tab, and typed nothing");
    d.key(Key::Escape);
    assert_eq!(d.focused().as_deref(), Some("settings-search"));
}

#[test]
fn return_opens_a_tab_and_opens_or_closes_a_folder() {
    let mut d = demo();
    d.enter();
    d.key(Key::Down);
    d.key(Key::Enter);
    assert_eq!(d.rt.state.b.current().active, Some(d.loose[1]));
    assert_eq!((d.row(), d.sent(Command::FocusPage(d.loose[1].0))), (None, 1), "its page has the keys");

    let mut d = demo();
    d.enter();
    (0..3).for_each(|_| d.key(Key::Up));
    assert_eq!(d.row(), Some(Row::Folder(d.folder)));
    let open = |d: &Demo| d.rt.state.b.current().folder(d.folder).unwrap().open;
    assert!(open(&d) && texts_in(&d.rt, "sidebar-keys").contains(&"Collapse".into()));
    d.key(Key::Enter);
    assert!(!open(&d) && d.row() == Some(Row::Folder(d.folder)));
    // → opens, then steps in; ← steps out, then closes.
    d.key(Key::Right);
    assert!(open(&d));
    d.key(Key::Right);
    assert_eq!(d.row(), Some(Row::Tab(d.in_folder[0])));
    d.key(Key::Left);
    assert!(open(&d) && d.row() == Some(Row::Folder(d.folder)));
    d.key(Key::Left);
    assert!(!open(&d));
}

#[test]
fn k_keeps_the_row_and_stops_keeping_it_and_the_selection_goes_with_it() {
    let mut d = demo();
    d.enter();
    let t = d.loose[0];
    d.letter("k");
    assert_eq!((d.kind(t), d.row()), (Some(TabKind::Kept), Some(Row::Tab(t))));
    assert_eq!(d.focused(), Some(format!("tab-{}", t.0)), "the focus crossed the line with it");
    assert!(texts_in(&d.rt, "sidebar-keys").contains(&"Stop keeping".into()));
    // Caps Lock types a capital.
    d.letter("K");
    assert_eq!(d.kind(t), Some(TabKind::Regular));
    // On a folder, the whole folder.
    while d.row() != Some(Row::Folder(d.folder)) {
        d.key(Key::Up);
    }
    d.letter("k");
    assert_eq!(d.rt.state.b.current().folder(d.folder).unwrap().section, Section::Kept);
    assert_eq!(d.row(), Some(Row::Folder(d.folder)));
}

/// L takes the row off the sidebar, in the word the menus use, and the next row has the keys.
#[test]
fn l_closes_a_tab_and_lets_go_of_a_folder_or_a_kept_link_with_undo() {
    let mut d = demo();
    d.enter();
    d.letter("l");
    assert!(d.rt.state.b.tab(d.loose[0]).is_none());
    assert_eq!((d.toast().as_str(), d.row()), ("Tab closed", Some(Row::Tab(d.loose[1]))));
    assert_eq!(d.rt.state.b.current().active.is_some(), true);
    assert!(d.replay.borrow().sent.iter().rev().find(|c| matches!(c, Command::FocusUi | Command::FocusPage(_))) == Some(&Command::FocusUi), "the keys stay");

    while d.row() != Some(Row::Folder(d.folder)) {
        d.key(Key::Up);
    }
    d.letter("l");
    assert!(d.rt.state.b.current().folder(d.folder).is_none());
    assert_eq!((d.toast().as_str(), d.row()), ("Let go of “Trip”", Some(Row::Tab(d.loose[1]))));
    assert_eq!(d.rt.state.b.archived_folders.len(), 1, "whole, on the shelf");

    // A kept link leaves too (its page alone closes with ⌘W): it waits on the shelf.
    d.key(Key::Up);
    assert_eq!(d.row(), Some(Row::Tab(d.kept)));
    assert!(texts_in(&d.rt, "sidebar-keys").contains(&"Let go".into()));
    d.letter("l");
    assert!(d.rt.state.b.tab(d.kept).is_none());
    assert_eq!(d.toast(), "Let go of “kept”");
    assert_eq!(d.rt.state.closed.last().map(|c| c.tab.id), Some(d.kept));
    let act = d.rt.state.visible_toast().and_then(|t| t.action.clone()).unwrap();
    d.rt.update(move |s, tx| s.run_toast_action(&act, tx));
    d.frames();
    assert_eq!(d.kind(d.kept), Some(TabKind::Kept), "Undo puts the link back");
}

/// In private browsing nothing is kept behind: L closes, and the last one ends the session.
#[test]
fn l_on_the_last_private_tab_ends_private_browsing_and_the_keys_leave() {
    let mut d = demo();
    d.rt.update(|s, _| {
        s.open_private();
        s.open_tab("https://p.example/");
        let t = s.b.current().active.unwrap();
        s.b.tab_mut(t).unwrap().loading = false;
    });
    d.frames();
    d.enter();
    assert!(texts_in(&d.rt, "sidebar-keys").contains(&"Close".into()));
    d.letter("l");
    assert!(!d.rt.state.b.in_private() && d.row().is_none());
}

/// Held down, K and L act once; the arrows repeat.
#[test]
fn a_held_letter_acts_once() {
    let mut d = demo();
    d.enter();
    let n = d.loose.len();
    d.letter("l");
    for _ in 0..5 {
        d.rt.repeat_key(KeyEvent { key: Key::Text("l".into()), mods: Mods::default() });
        d.rt.repeat_key(KeyEvent { key: Key::Text("k".into()), mods: Mods::default() });
        d.rt.repeat_key(KeyEvent { key: Key::Enter, mods: Mods::default() });
        d.frames();
    }
    assert_eq!(d.rt.state.b.current().tabs.len(), n - 1);
    assert!(d.row().is_some());
    d.rt.repeat_key(KeyEvent { key: Key::Up, mods: Mods::default() });
    d.frames();
    assert_ne!(d.row(), Some(Row::Tab(d.loose[1])));
}

/// A hidden sidebar shows for the keys and hides again, however they leave.
#[test]
fn a_hidden_sidebar_shows_for_the_keys_and_hides_again() {
    for how in ["escape", "return", "bar", "click"] {
        let mut d = demo();
        d.rt.update(|s, _| {
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        });
        d.frames();
        d.enter();
        assert!(d.rt.state.sidebar, "{how}");
        for _ in 0..40 {
            d.rt.frame(1.0 / 60.0);
        }
        assert_eq!(d.focused(), Some(format!("tab-{}", d.loose[0].0)), "{how}: the row took the focus as it slid in");
        match how {
            "escape" => d.key(Key::Escape),
            "return" => d.key(Key::Enter),
            "bar" => {
                d.rt.key(cmd('t'));
                d.frames();
            }
            _ => {
                let mut r = d.replay.borrow_mut();
                r.world = World { key_page: Some(d.loose[0].0), pressed_ago: Some(0.02), ..World::default() };
                r.deliver(Event::PageFocused(d.loose[0].0));
                drop(r);
                d.frames();
            }
        }
        assert!(!d.rt.state.sidebar && d.row().is_none(), "{how}");
    }
    // Shown before, it stays.
    let mut d = demo();
    d.enter();
    d.key(Key::Escape);
    assert!(d.rt.state.sidebar);
}

/// A click in the page keeps the keys there; Chromium focusing a page by itself does not.
#[test]
fn a_page_takes_the_keys_by_a_click_and_never_by_loading() {
    let mut d = demo();
    d.enter();
    let page = d.loose[0].0;
    // We had just acted, or the page is loading: taken back.
    let focused_itself = |d: &mut Demo| {
        let ui = d.sent(Command::FocusUi);
        d.replay.borrow_mut().world.key_page = Some(page);
        d.replay.borrow_mut().deliver(Event::PageFocused(page));
        d.rt.frame(1.0 / 60.0);
        d.replay.borrow_mut().world.key_page = None;
        d.frames();
        d.sent(Command::FocusUi) - ui
    };
    assert_eq!((focused_itself(&mut d), d.row().is_some()), (1, true));
    for _ in 0..180 {
        d.rt.frame(1.0 / 60.0);
    }
    d.rt.update(move |s, _| s.b.tab_mut(TabId(page)).unwrap().loading = true);
    assert_eq!((focused_itself(&mut d), d.row().is_some()), (1, true));
    // Long after, on a page at rest, something of the person's did it (VoiceOver): the page's.
    d.rt.update(move |s, _| s.b.tab_mut(TabId(page)).unwrap().loading = false);
    assert_eq!((focused_itself(&mut d), d.row()), (0, None));

    let mut d = demo();
    d.enter();
    d.replay.borrow_mut().world = World { key_page: Some(page), pressed_ago: Some(0.05), ..World::default() };
    d.replay.borrow_mut().deliver(Event::PageFocused(page));
    d.frames();
    assert_eq!(d.row(), None);
    d.letter("l");
    assert!(d.rt.state.b.tab(TabId(page)).is_some());
}

/// Everything else that takes the keys ends it: another app, the bar, a tab or a Space by its key,
/// a click on a tab. A name being typed gets its letters.
#[test]
fn letters_never_reach_a_row_once_the_keys_are_elsewhere() {
    let n = |d: &Demo| d.rt.state.b.tabs.len();
    for how in ["app", "bar", "tab", "space", "click", "rename", "folder-rename", "confirm", "hide"] {
        let mut d = demo();
        d.enter();
        let before = n(&d);
        match how {
            "app" => d.replay.borrow_mut().world.app_active = false,
            "bar" => {
                d.rt.key(cmd('t'));
            }
            "tab" => {
                d.rt.key(cmd('1'));
            }
            "space" => d.rt.update(|s, _| s.cycle_space(1)),
            "click" => {
                let r = rect_of(&d.rt, &format!("tab-{}", d.loose[0].0)).unwrap();
                click_point(&mut d.rt, r[0] + 120.0, r[1] + 17.0);
            }
            "rename" => d.rt.update(|s, tx| s.start_space_rename(s.b.active_space, tx)),
            "folder-rename" => {
                let f = d.folder;
                d.rt.update(move |s, tx| s.start_folder_editor(Some(f), Section::Regular, vec![], tx));
            }
            "confirm" => d.rt.update(|s, tx| s.run(lointain_core::commands::Action::ArchiveSpace, tx)),
            _ => {
                d.rt.key(cmd('s'));
            }
        }
        d.frames();
        assert_eq!(d.row(), None, "{how}");
        d.letter("l");
        d.letter("k");
        assert_eq!(n(&d), before, "{how}");
        match how {
            "bar" => assert_eq!(d.rt.state.bar.query.text, "lk"),
            "rename" => assert_eq!(d.rt.state.renaming.as_ref().unwrap().1.text, "lk"),
            "folder-rename" => assert_eq!(d.rt.state.folder_editor.as_ref().unwrap().input.text, "lk"),
            // Coming back to the app, the page has the keys.
            "app" | "hide" => assert!(d.sent(Command::FocusPage(d.loose[0].0)) >= 1, "{how}"),
            _ => {}
        }
    }
}

/// A row's menu borrows the keys: they come back to the row when it closes.
#[test]
fn a_rows_menu_has_the_keys_until_it_closes() {
    let mut d = demo();
    d.enter();
    let t = d.loose[0];
    let r = rect_of(&d.rt, &format!("tab-{}", t.0)).unwrap();
    d.rt.update(move |s, _| s.open_tab_menu_at(t, lointain::tab_menu::Section::Root, r, format!("tab-{}", t.0), true));
    d.frames();
    d.letter("l");
    assert!(d.rt.state.b.tab(t).is_some());
    d.key(Key::Escape);
    assert!(d.rt.state.tab_menu.is_none());
    assert_eq!(d.row(), Some(Row::Tab(t)));
    d.letter("l");
    assert!(d.rt.state.b.tab(t).is_none());
}

/// The selected row goes by itself (an agent closes it): the keys go to the tab on screen.
#[test]
fn a_row_that_goes_away_leaves_the_keys_on_the_current_tab() {
    let mut d = demo();
    d.enter();
    d.key(Key::Down);
    let gone = d.loose[1];
    d.rt.update(move |s, _| s.b.close_tab(gone).map(|_| ()).unwrap());
    // A key already on its way was for the row that went, not for the tab on screen.
    d.letter("l");
    assert_eq!(d.row(), Some(Row::Tab(d.loose[0])));
    assert!(d.rt.state.b.tab(d.loose[0]).is_some(), "the tab on screen was not closed");
    for _ in 0..100 {
        d.rt.frame(1.0 / 60.0);
    }
    d.letter("l");
    assert!(d.rt.state.b.tab(d.loose[0]).is_none(), "a moment later L is this row's");
}

/// From the bar and from Find the key goes straight to the sidebar.
#[test]
fn the_key_works_from_the_bar_and_from_find() {
    for open in ['t', 'f'] {
        let mut d = demo();
        d.rt.key(cmd(open));
        d.frames();
        assert!(d.rt.state.bar.open);
        d.rt.key(KeyEvent { key: Key::Command('s'), mods: Mods { cmd: true, alt: true, ..Default::default() } });
        d.frames();
        assert!(!d.rt.state.bar.open && d.row() == Some(Row::Tab(d.loose[0])), "{open}");
        d.key(Key::Escape);
        assert_eq!(d.replay.borrow().sent.last(), Some(&Command::FocusPage(d.loose[0].0)));
    }
}

/// While it is on and nothing changes, a frame asks for nothing.
#[test]
fn at_rest_it_costs_no_redraw() {
    let mut d = demo();
    d.enter();
    for _ in 0..60 {
        d.rt.frame(1.0 / 60.0);
    }
    let (before, sent) = (crate::common::redraws(), d.replay.borrow().sent.len());
    for _ in 0..30 {
        d.rt.frame(1.0 / 60.0);
    }
    assert_eq!((crate::common::redraws(), d.replay.borrow().sent.len()), (before, sent));
}
