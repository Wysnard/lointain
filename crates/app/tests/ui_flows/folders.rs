//! Folders as Lointain's one grouping unit, driven headlessly: an agent's folder kept or let go
//! from its menu, a whole folder kept by dragging it into the Kept section, the colour submenu,
//! and the bar's folder commands (keep, search in this folder, archive and restore, duplicate,
//! split).

use std::cell::RefCell;
use std::rc::Rc;

use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::scope::{BarScope, CommandScope};
use lointain_core::theme::Theme;
use lointain_core::{Browser, FolderId, Section, SpaceColor, SpaceId, TabId, TabKind};
use lointain_engine::Command;
use lointain_engine::seam::{Replay, Step, World};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

use crate::common::{click_point, cmd, cmd_shift, hold, rect_of, texts_in};

fn harness(tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(vec![Step::Got(lointain_engine::Event::Ready)]);
    replay.borrow_mut().world = World::default();
    let name = std::thread::current().name().unwrap_or("folders").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-folders-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(dir, Config::default(), Theme::default_theme(), Browser::first_run(&Config::default().spaces), vec![], Default::default(), engine);
    s.set_keymap(Default::default());
    s.bar_inline = true;
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 1024.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    (rt, replay)
}

fn open_tab(s: &mut State, sp: SpaceId, url: &str, title: &str) -> TabId {
    let id = s.b.new_tab(sp, url).unwrap();
    if let Some(t) = s.b.tab_mut(id) {
        t.title = title.into();
        t.loading = false;
    }
    s.created.insert(id);
    id
}

/// An agent's folder of two live tabs (pages made), handed back when `done`.
fn agent_folder(s: &mut State, name: &str, done: bool) -> (FolderId, Vec<TabId>) {
    let sp = s.b.active_space;
    let f = s.b.create_agent_folder(sp, name, "claude").unwrap();
    let mut ids = vec![];
    for (i, url) in ["https://a.example/x", "https://b.example/y"].iter().enumerate() {
        let id = s.b.new_tab_in_folder(sp, f, url).unwrap();
        if let Some(t) = s.b.tab_mut(id) {
            t.title = format!("{name} {i}");
            t.loading = false;
        }
        s.created.insert(id);
        ids.push(id);
    }
    if done {
        s.b.hand_back_folder(sp, f).unwrap();
    }
    (f, ids)
}

fn frames(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

fn press(rt: &mut Runtime<State>, key: Key, cmd: bool) {
    let mut mods = Mods::default();
    mods.cmd = cmd;
    rt.key(KeyEvent { key, mods });
    frames(rt);
}

fn type_str(rt: &mut Runtime<State>, s: &str) {
    for c in s.chars() {
        rt.key(KeyEvent { key: Key::Text(c.to_string()), mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    }
    rt.frame(1.0 / 60.0);
}

/// Runs a bar command by typing its title and pressing Enter.
fn bar(rt: &mut Runtime<State>, words: &str) {
    press(rt, Key::Command('l'), true);
    assert!(rt.state.bar.open);
    type_str(rt, words);
    press(rt, Key::Enter, false);
}

fn right_click(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("expected element {key:?}"));
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    frames(rt);
}

fn menu_texts(rt: &Runtime<State>) -> Vec<String> {
    rt.elements().into_iter().filter(|e| !e.exiting).filter_map(|e| e.text).collect()
}

fn click_text(rt: &mut Runtime<State>, label: &str) {
    let r = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.text.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("nothing reads {label:?}; on screen: {:?}", menu_texts(rt)))
        .rect;
    click_point(rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    frames(rt);
}

#[test]
fn an_agents_folder_shows_its_mark_and_is_kept_or_let_go_from_its_menu() {
    let (mut fa, mut fb) = (FolderId(0), FolderId(0));
    let mut b_tabs = vec![];
    let (mut rt, replay) = harness(|s| {
        let sp = s.b.active_space;
        let mine = open_tab(s, sp, "https://mine.example", "Mine");
        s.b.select_tab(mine).unwrap();
        fa = agent_folder(s, "Flights", true).0;
        (fb, b_tabs) = agent_folder(s, "Hotels", true);
    });
    // The quiet mark names the agent and says the run is over.
    let mark = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(&format!("folder-agent-{}", fa.0))).expect("agent mark");
    assert_eq!(mark.label.as_deref(), Some("Handed back: claude"));

    right_click(&mut rt, &format!("folder-{}", fa.0));
    let texts = menu_texts(&rt);
    let keep = texts.iter().rposition(|t| t == "Keep").expect("Keep leads an agent's menu");
    // The row's own pills read "Keep" and "Let go" too: the menu's come after them.
    let go = keep + 1 + texts[keep + 1..].iter().position(|t| t == "Let go").expect("Let go is offered");
    assert!(keep < go && texts.iter().position(|t| t == "Rename folder").unwrap() > go, "{texts:?}");
    click_key(&mut rt, "tab-menu-item-0");
    let f = rt.state.b.current().folder(fa).unwrap();
    assert_eq!((f.section, f.owner.clone()), (Section::Kept, None));
    assert!(f.tabs.iter().all(|&t| rt.state.b.current().tab_kind(t) == Some(TabKind::Kept)));
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some(&format!("folder-agent-{}", fa.0))), "the mark goes once kept");

    right_click(&mut rt, &format!("folder-{}", fb.0));
    // The menu's row, drawn above the folder's own "Let go" pill.
    let r = rt.elements().into_iter().filter(|e| !e.exiting && e.text.as_deref() == Some("Let go")).last().expect("menu row").rect;
    click_point(&mut rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    frames(&mut rt);
    assert!(rt.state.b.current().folder(fb).is_none());
    assert!(b_tabs.iter().all(|t| rt.state.b.tab(*t).is_none()));
    let sent = replay.borrow().sent.clone();
    for (t, n) in b_tabs.iter().zip(1..) {
        assert!(sent.contains(&hold(t.0, n)), "the page of {t:?} closes; sent {sent:?}");
    }
    // Undo brings the folder back, with its agent.
    rt.state.undo_move();
    let back = rt.state.b.current().folders.iter().find(|f| f.name == "Hotels").expect("undo restores the folder");
    assert_eq!(back.owner.as_ref().map(|o| o.agent.as_str()), Some("claude"));
}

#[test]
fn dragging_an_agents_folder_into_kept_keeps_it_whole() {
    let (mut agent, mut refs) = (FolderId(0), FolderId(0));
    let mut tabs = vec![];
    let (mut rt, _) = harness(|s| {
        let sp = s.b.active_space;
        let k = open_tab(s, sp, "https://ref.example", "Ref");
        s.b.keep_tab(k).unwrap();
        refs = s.b.create_folder(sp, "Refs", Section::Kept, &[k]).unwrap();
        (agent, tabs) = agent_folder(s, "Research", false);
        s.b.select_tab(k).unwrap();
    });
    let target = rect_of(&rt, &format!("folder-{}", refs.0)).unwrap();
    let src = rect_of(&rt, &format!("folder-{}", agent.0)).unwrap();
    let (sx, sy) = (src[0] + src[2] * 0.5, src[1] + src[3] * 0.5);
    rt.pointer_move(sx, sy);
    rt.pointer_down(sx, sy);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(sx, sy - 10.0);
    rt.frame(1.0 / 60.0);
    // The upper half of Refs' header: before it, among the kept folders.
    let (tx, ty) = (target[0] + target[2] * 0.5, target[1] + target[3] * 0.25);
    rt.pointer_move(tx, ty);
    frames(&mut rt);
    rt.pointer_up(tx, ty);
    frames(&mut rt);
    let sp = rt.state.b.current();
    let f = sp.folder(agent).unwrap();
    assert_eq!(f.section, Section::Kept, "dropped among kept folders, the folder is kept");
    assert_eq!(f.owner, None, "keeping it ends the agent's run");
    assert!(tabs.iter().all(|&t| sp.tab_kind(t) == Some(TabKind::Kept)));
    assert_eq!(sp.folders_in(Section::Kept).map(|f| f.id).collect::<Vec<_>>(), vec![agent, refs]);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Kept “Research”"));
    // Its Undo brings the folder back waiting for the person, not as a run with no agent.
    rt.state.undo_move();
    frames(&mut rt);
    let f = rt.state.b.current().folder(agent).unwrap();
    assert_eq!(f.section, Section::Regular);
    assert!(f.owner.as_ref().is_some_and(|o| o.done), "back handed back: {:?}", f.owner);
}

/// A space archived while an agent works in one of its folders: Restore, and the Undo of the
/// archive, bring the folder back waiting for the person (fresh review, M3).
#[test]
fn archiving_a_space_ends_its_agent_runs() {
    let work = std::cell::Cell::new(SpaceId(0));
    let (mut rt, _) = harness(|s| {
        let w = s.b.spaces[1].id;
        work.set(w);
        let f = s.b.create_agent_folder(w, "Research", "claude").unwrap();
        s.b.new_tab_in_folder(w, f, "https://r.example").unwrap();
    });
    let waiting = |rt: &Runtime<State>| {
        rt.state.b.spaces.iter().flat_map(|sp| sp.folders.iter()).find(|f| f.name == "Research").map(|f| f.owner.as_ref().is_some_and(|o| o.done))
    };
    rt.state.archive_space(work.get());
    frames(&mut rt);
    assert_eq!(waiting(&rt), None, "archived with its space");
    assert!(rt.state.can_undo_move());
    rt.state.undo_move();
    frames(&mut rt);
    assert_eq!(waiting(&rt), Some(true), "the Undo brings it back waiting");
    let back = rt.state.b.spaces.iter().find(|sp| sp.folders.iter().any(|f| f.name == "Research")).unwrap().id;
    rt.state.archive_space(back);
    frames(&mut rt);
    let id = rt.state.b.archived.last().expect("archived space").id;
    rt.state.restore_archived_space(id);
    frames(&mut rt);
    assert_eq!(waiting(&rt), Some(true), "Restore brings it back waiting");
}

#[test]
fn a_folder_takes_a_colour_from_its_menu_and_back_its_spaces() {
    let mut f = FolderId(0);
    let (mut rt, _) = harness(|s| {
        let sp = s.b.active_space;
        let t = open_tab(s, sp, "https://t.example", "T");
        f = s.b.create_folder(sp, "Trip", Section::Regular, &[t]).unwrap();
        s.b.select_tab(t).unwrap();
    });
    right_click(&mut rt, &format!("folder-{}", f.0));
    click_text(&mut rt, "Folder colour");
    let texts = menu_texts(&rt);
    assert!(texts.iter().any(|t| t == "Space colour (Grey)") && texts.iter().any(|t| t == "Custom #hex…"), "{texts:?}");
    click_text(&mut rt, "Green");
    let green = lointain_core::theme::space_palette_index("green").unwrap();
    assert_eq!(rt.state.b.current().folder(f).unwrap().color, Some(SpaceColor::Palette(green)));
    // From the bar: back to the space's colour, then a hex of its own.
    bar(&mut rt, "Folder colour");
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::FolderColour)));
    type_str(&mut rt, "space colour");
    press(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.b.current().folder(f).unwrap().color, None);
    bar(&mut rt, "Folder colour");
    type_str(&mut rt, "#3366aa");
    press(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.b.current().folder(f).unwrap().color, Some(SpaceColor::Own("#3366AA".into())));
}

#[test]
fn the_bar_keeps_searches_archives_restores_duplicates_and_splits_a_folder() {
    let mut f = FolderId(0);
    let mut ids = vec![];
    let mut loose = TabId(0);
    let (mut rt, _) = harness(|s| {
        let sp = s.b.active_space;
        loose = open_tab(s, sp, "https://loose.example", "Loose");
        let a = open_tab(s, sp, "https://alps.example/huts", "Alpine huts");
        let b = open_tab(s, sp, "https://alps.example/trains", "Mountain trains");
        f = s.b.create_folder(sp, "Alps", Section::Regular, &[a, b]).unwrap();
        ids = vec![a, b];
        s.b.select_tab(loose).unwrap();
    });
    // Outside a folder the folder commands stay out of the bar (the search row says the words).
    press(&mut rt, Key::Command('l'), true);
    type_str(&mut rt, "this folder");
    let titles: Vec<String> = rt.state.results().iter().map(|it| it.title.clone()).collect();
    assert!(titles.iter().all(|t| t == "this folder" || !t.contains("this folder")), "no folder commands outside a folder: {titles:?}");
    press(&mut rt, Key::Escape, false);
    press(&mut rt, Key::Escape, false);

    rt.state.select(ids[0]);
    frames(&mut rt);
    // Search in this folder: only its tabs, and Enter switches.
    bar(&mut rt, "Search in alps");
    assert_eq!(rt.state.bar.scope, Some(BarScope::Folder(f)));
    type_str(&mut rt, "trains");
    let rows = rt.state.scope_items();
    assert_eq!(rows[0].title, "Mountain trains", "{:?}", rows.iter().map(|r| &r.title).collect::<Vec<_>>());
    assert!(rows.iter().all(|r| r.title != "Loose"), "a tab outside the folder never shows");
    press(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.b.current().active, Some(ids[1]));

    // Split two tabs in this folder.
    bar(&mut rt, "Split two tabs in alps");
    assert!(rt.state.b.active_split().is_some_and(|sp| sp.has(ids[0]) && sp.has(ids[1])));

    // Duplicate, then keep the original and move it back to regular tabs.
    bar(&mut rt, "Duplicate alps");
    assert!(rt.state.b.current().folders.iter().any(|x| x.name == "Alps (2)" && x.tabs.len() == 2));
    bar(&mut rt, "Keep alps");
    assert_eq!(rt.state.b.current().folder(f).unwrap().section, Section::Kept);
    bar(&mut rt, "Move folder to regular tabs");
    assert_eq!(rt.state.b.current().folder(f).unwrap().section, Section::Regular);

    // Archive it, then restore it from Archived folders.
    rt.state.select(ids[0]);
    frames(&mut rt);
    bar(&mut rt, "Archive alps");
    assert!(rt.state.b.current().folder(f).is_none());
    assert_eq!(rt.state.b.archived_folders.len(), 1);
    bar(&mut rt, "Archived folders");
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::Shelf)));
    press(&mut rt, Key::Enter, false);
    let back = rt.state.b.current().folders.iter().find(|x| x.name == "Alps").expect("restored");
    let urls: Vec<String> = back.tabs.iter().map(|t| rt.state.b.tab(*t).unwrap().url.clone()).collect();
    assert_eq!(urls, ["https://alps.example/huts", "https://alps.example/trains"]);
    assert!(rt.state.b.archived_folders.is_empty());
}

/// Search in this folder opened from another folder's menu acts on that folder, not on the
/// active tab's (review F1); its close-all row closes that folder's pages.
#[test]
fn a_folder_scope_opened_from_its_menu_acts_on_that_folder() {
    let (mut mine, mut other) = (FolderId(0), FolderId(0));
    let mut other_tab = TabId(0);
    let (mut rt, _) = harness(|s| {
        let sp = s.b.active_space;
        let a = open_tab(s, sp, "https://mine.example/a", "Mine A");
        let b = open_tab(s, sp, "https://mine.example/b", "Mine B");
        mine = s.b.create_folder(sp, "Mine", Section::Regular, &[a, b]).unwrap();
        other_tab = open_tab(s, sp, "https://other.example", "Other A");
        other = s.b.create_folder(sp, "Other", Section::Regular, &[other_tab]).unwrap();
        s.b.select_tab(a).unwrap();
    });
    right_click(&mut rt, &format!("folder-{}", other.0));
    click_text(&mut rt, "Search in this folder");
    assert_eq!(rt.state.bar.scope, Some(BarScope::Folder(other)));
    type_str(&mut rt, "duplicate");
    press(&mut rt, Key::Enter, false);
    let names: Vec<String> = rt.state.b.current().folders.iter().map(|f| f.name.clone()).collect();
    assert!(names.contains(&"Other (2)".to_string()) && !names.contains(&"Mine (2)".to_string()), "{names:?}");
    // Close all from the bar's folder rows, on the folder the scope shows.
    rt.state.open_folder_scope(other, &mut rune::Tx::default());
    frames(&mut rt);
    type_str(&mut rt, "close all");
    press(&mut rt, Key::Enter, false);
    assert!(rt.state.b.tab(other_tab).is_none(), "Other's tab closed");
    assert_eq!(rt.state.b.current().folder(mine).unwrap().tabs.len(), 2, "Mine untouched");
}

/// Letting go of a folder, kept or regular, sends it whole to the shelf (review F2, and the shelf).
#[test]
fn letting_go_keeps_a_folder_recoverable() {
    let (mut refs, mut task) = (FolderId(0), FolderId(0));
    let (mut rt, _) = harness(|s| {
        let sp = s.b.active_space;
        let k = open_tab(s, sp, "https://ref.example/a", "Ref A");
        s.b.keep_tab(k).unwrap();
        refs = s.b.create_folder(sp, "Refs", Section::Kept, &[k]).unwrap();
        let t = open_tab(s, sp, "https://task.example", "Task");
        task = s.b.create_folder(sp, "Task", Section::Regular, &[t]).unwrap();
        let loose = open_tab(s, sp, "https://loose.example", "Loose");
        s.b.select_tab(loose).unwrap();
    });
    // A kept folder's menu and the bar's folder scope both offer it, and no other word for it.
    right_click(&mut rt, &format!("folder-{}", refs.0));
    let menu = menu_texts(&rt);
    assert_eq!(menu.iter().filter(|t| *t == "Let go").count(), 1, "{menu:?}");
    assert!(!menu.iter().any(|t| t.contains("Archive") || t.contains("Remove")), "{menu:?}");
    press(&mut rt, Key::Escape, false);
    rt.state.open_folder_scope(refs, &mut rune::Tx::default());
    frames(&mut rt);
    type_str(&mut rt, "let go");
    press(&mut rt, Key::Enter, false);
    assert!(rt.state.b.current().folder(refs).is_none());
    assert_eq!(rt.state.b.archived_folders.iter().map(|a| a.folder.name.as_str()).collect::<Vec<_>>(), ["Refs"]);
    right_click(&mut rt, &format!("folder-{}", task.0));
    click_text(&mut rt, "Let go");
    assert!(rt.state.b.current().folder(task).is_none());
    assert_eq!(rt.state.b.archived_folders.iter().map(|a| a.folder.name.as_str()).collect::<Vec<_>>(), ["Refs", "Task"]);
    assert!(rt.state.closed.is_empty(), "its tabs went with it: ⇧⌘T has none of them");
}

/// What a folder is, for comparing it with itself after it came back (its ids are new).
fn shape(rt: &Runtime<State>) -> Vec<(String, Section, bool, Option<lointain_core::SpaceColor>, Vec<(String, String, bool, Option<String>)>)> {
    let tab = |t: &TabId| rt.state.b.tab(*t).map(|t| (t.url.clone(), t.title.clone(), t.open, t.saved_url.clone())).unwrap();
    rt.state.b.current().folders.iter().map(|f| (f.name.clone(), f.section, f.open, f.color.clone(), f.tabs.iter().map(tab).collect())).collect()
}

/// A folder let go comes back whole, by Undo or from the shelf: name, colour, section, order,
/// place among its Space's folders, kept origins. Undo also brings back the split one of its tabs
/// was in and the tab that was active, and works after an unrelated change. Kept and regular alike.
#[test]
fn a_folder_let_go_comes_back_whole_to_its_place() {
    for section in [Section::Kept, Section::Regular] {
        let (mut fid, mut loose, mut pair) = (FolderId(0), TabId(0), TabId(0));
        let (mut rt, _) = harness(|s| {
            let sp = s.b.active_space;
            for name in ["First", "Trip", "Last"] {
                let tabs: Vec<TabId> = ["a", "b"].iter().map(|p| open_tab(s, sp, &format!("https://{name}.example/{p}"), &format!("{name} {p}"))).collect();
                let f = s.b.create_folder(sp, name, section, &tabs).unwrap();
                if name == "Trip" {
                    (fid, pair) = (f, tabs[1]);
                }
            }
            s.b.set_folder_color(sp, fid, Some(lointain_core::SpaceColor::Own("#aabbcc".into()))).unwrap();
            loose = open_tab(s, sp, "https://loose.example", "Loose");
            s.b.split(pair, loose, lointain_core::Side::Right).unwrap();
            s.b.select_tab(pair).unwrap();
        });
        let before = shape(&rt);
        rt.state.let_go_folder(fid);
        frames(&mut rt);
        assert_eq!((rt.state.b.current().folders.len(), rt.state.b.current().splits.len()), (2, 0));
        let sp = rt.state.b.active_space;
        rt.state.b.rename_space(sp, "Renamed since").unwrap();
        rt.state.undo_move();
        frames(&mut rt);
        assert_eq!(shape(&rt), before, "{section:?}: Undo");
        let f = rt.state.b.current().folders[1].clone();
        assert_eq!(rt.state.b.current().active, Some(f.tabs[1]));
        assert!(rt.state.b.active_split().is_some_and(|x| x.has(f.tabs[1]) && x.has(loose)));
        assert!(rt.state.b.archived_folders.is_empty());

        rt.state.let_go_folder(f.id);
        frames(&mut rt);
        let id = rt.state.b.archived_folders[0].id;
        rt.state.restore_archived_folder(id);
        frames(&mut rt);
        assert_eq!(shape(&rt), before, "{section:?}: from the shelf");
        assert!(rt.state.b.check().is_empty(), "{:?}", rt.state.b.check());
    }
}

/// In private browsing letting go closes for good: nothing reaches the shelf or a saved session,
/// and nothing says otherwise.
#[test]
fn a_private_folder_never_reaches_the_shelf() {
    for section in [Section::Kept, Section::Regular] {
        let (mut rt, _) = harness(|s| s.open_private());
        let sp = rt.state.b.active_space;
        let t = open_tab(&mut rt.state, sp, "https://secret.example", "Secret");
        open_tab(&mut rt.state, sp, "https://other.example", "Other");
        let f = rt.state.b.create_folder(sp, "Hidden", section, &[t]).unwrap();
        rt.state.let_go_folder(f);
        frames(&mut rt);
        assert!(rt.state.b.archived_folders.is_empty());
        assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Closed “Hidden”"));
        let saved = serde_json::to_string(&lointain_core::session::save(&rt.state.b)).unwrap();
        assert!(!saved.contains("secret") && !saved.contains("Hidden"));
        rt.state.end_private();
        assert!(rt.state.closed.is_empty());
    }
}

/// A handed-back folder is answered from the bar while the person is on another tab, and its
/// mark says the run is over (review F3).
#[test]
fn the_bar_keeps_or_lets_go_of_a_handed_back_folder_from_any_tab() {
    let (mut a, mut b) = (FolderId(0), FolderId(0));
    let (mut rt, _) = harness(|s| {
        let sp = s.b.active_space;
        let mine = open_tab(s, sp, "https://mine.example", "Mine");
        a = agent_folder(s, "Flights", true).0;
        b = agent_folder(s, "Hotels", true).0;
        agent_folder(s, "Trains", false);
        s.b.select_tab(mine).unwrap();
    });
    let titles: Vec<String> = {
        press(&mut rt, Key::Command('l'), true);
        type_str(&mut rt, "keep");
        rt.state.results().into_iter().map(|it| it.title).collect()
    };
    assert!(titles.iter().any(|t| t == "Keep “Flights”") && !titles.iter().any(|t| t == "Keep “Trains”"), "only handed-back folders: {titles:?}");
    press(&mut rt, Key::Escape, false);
    press(&mut rt, Key::Escape, false);
    bar(&mut rt, "Keep “Flights”");
    assert_eq!(rt.state.b.current().folder(a).map(|f| (f.section, f.owner.is_none())), Some((Section::Kept, true)));
    bar(&mut rt, "Let go of “Hotels”");
    assert!(rt.state.b.current().folder(b).is_none());
}

/// The Keep row in the bar says what the run found, as the agent's words; Let go keeps the count.
#[test]
fn the_bar_shows_what_a_handed_back_run_found_on_its_keep_row() {
    let (mut rt, _) = harness(|s| {
        let sp = s.b.active_space;
        let fid = agent_folder(s, "Flights", true).0;
        s.b.set_folder_result(sp, fid, "Two fares under 90 euros.").unwrap();
    });
    press(&mut rt, Key::Command('t'), true);
    let rows: Vec<(String, String)> = rt.state.results().into_iter().take(2).map(|it| (it.title, it.subtitle)).collect();
    assert_eq!(rows[0], ("Keep “Flights”".to_string(), "Your agent: “Two fares under 90 euros.”".to_string()));
    assert_eq!(rows[1], ("Let go of “Flights”".to_string(), "From your agent · 2 tabs".to_string()));
}

/// After a hand-back, the careful answer is the easy one (review r2 F1, F2): an empty ⌘T leads
/// with the waiting folder, "keep" and Enter keeps it (not the tab you are on), and the row
/// itself carries Keep and Let go.
#[test]
fn a_handed_back_folder_is_answered_from_an_empty_bar_keep_enter_or_its_row() {
    let (mut a, mut b) = (FolderId(0), FolderId(0));
    let mut mine = TabId(0);
    let (mut rt, _) = harness(|s| {
        let sp = s.b.active_space;
        mine = open_tab(s, sp, "https://mine.example", "Mine");
        a = agent_folder(s, "Flights", true).0;
        b = agent_folder(s, "Hotels", true).0;
        s.b.select_tab(mine).unwrap();
    });
    press(&mut rt, Key::Command('t'), true);
    let first = rt.state.results().into_iter().next().map(|it| (it.title, it.subtitle));
    assert_eq!(first, Some(("Keep “Flights”".to_string(), "From your agent · 2 tabs".to_string())));
    // "keep" + Enter keeps its old meaning; on into the folder's name it keeps the folder.
    type_str(&mut rt, "keep");
    press(&mut rt, Key::Enter, false);
    frames(&mut rt);
    assert_eq!(rt.state.b.current().folder(a).map(|f| f.section), Some(Section::Regular), "keep alone does not answer the folder");
    assert_ne!(rt.state.b.current().tab_kind(mine), Some(TabKind::Regular), "keep alone kept the tab you are on");
    press(&mut rt, Key::Command('t'), true);
    type_str(&mut rt, "keep “fl");
    press(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.b.current().folder(a).map(|f| f.section), Some(Section::Kept));
    // The row's own Let go answers the other: it shows on hover.
    let r = rect_of(&rt, &format!("folder-{}", b.0)).unwrap();
    rt.pointer_move(r[0] + 20.0, r[1] + r[3] * 0.5);
    frames(&mut rt);
    rect_of(&rt, &format!("folder-let-go-{}", b.0)).expect("Let go shows on hover");
    click_key(&mut rt, &format!("folder-let-go-{}", b.0));
    assert!(rt.state.b.current().folder(b).is_none());
}

/// Deleting a folder from the shelf asks first, as for a Space (review r2 F5).
#[test]
fn deleting_an_archived_folder_asks_first() {
    let (mut rt, _) = harness(|s| {
        let sp = s.b.active_space;
        let t = open_tab(s, sp, "https://old.example", "Old");
        let f = s.b.create_folder(sp, "Old plans", Section::Regular, &[t]).unwrap();
        s.b.archive_folder(sp, f, lointain_core::session::unix_now_secs()).unwrap();
    });
    bar(&mut rt, "Archived folders");
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::Shelf)));
    let mut mods = Mods::default();
    mods.cmd = true;
    rt.key(KeyEvent { key: Key::Backspace, mods });
    frames(&mut rt);
    assert!(matches!(rt.state.confirm, Some(lointain::confirm::SpaceConfirm::DeleteShelved { .. })));
    press(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.b.archived_folders.len(), 1, "Enter on the untouched confirm cancels");
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::Shelf)), "back on the shelf");
    rt.key(KeyEvent { key: Key::Backspace, mods });
    frames(&mut rt);
    rt.click("confirm-primary");
    frames(&mut rt);
    assert!(rt.state.b.archived_folders.is_empty());
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("expected element {key:?}"));
    click_point(rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    frames(rt);
}

/// With a folder waiting, everyday words in the bar never act on it (review r3 F1); the folder
/// commands are found by the name they show (F2); the waiting folder has commands of its own a
/// key can be given to (F4); and letting a folder go can be undone after the browser moved on (F6).
#[test]
fn everyday_words_never_answer_a_waiting_folder_and_its_own_commands_do() {
    let mut a = FolderId(0);
    let mut transit = FolderId(0);
    let mut mine = TabId(0);
    let (mut rt, _) = harness(|s| {
        let sp = s.b.active_space;
        mine = open_tab(s, sp, "https://mine.example", "Mine");
        transit = s.b.create_folder(sp, "Transit", Section::Regular, &[mine]).unwrap();
        a = agent_folder(s, "Hut availability", true).0;
        s.b.select_tab(mine).unwrap();
    });
    use lointain_core::commands::{Action, Target};
    // Anything that answers a waiting folder, by any target: its rows and the two commands.
    let answers = |t: &Target| {
        matches!(t, Target::Mod(m) if m.starts_with("folder:"))
            || matches!(t, Target::Action(Action::KeepWaitingFolder | Action::LetGoWaitingFolder))
    };
    let words = ["close", "go", "back", "claude", "hut", "cl", "folder", "agent", "waiting", "answer", "handed", "let", "le", "let g", "kee", "k", "keep the", "let go of the"];
    for q in words {
        press(&mut rt, Key::Command('t'), true);
        type_str(&mut rt, q);
        let first = rt.state.results().into_iter().next().map(|it| it.target);
        assert!(!first.as_ref().is_some_and(answers), "{q:?} leads with an answer to a waiting folder: {first:?}");
        press(&mut rt, Key::Escape, false);
        press(&mut rt, Key::Escape, false);
    }
    assert!(rt.state.b.current().folder(a).is_some_and(|f| f.owner.as_ref().is_some_and(|o| o.done)), "still waiting");
    // "keep" keeps its old meaning first (Keep for the tab you are on), the folder's Keep right
    // after; on into the folder's name, the folder's row leads.
    press(&mut rt, Key::Command('t'), true);
    type_str(&mut rt, "keep");
    let rows: Vec<Target> = rt.state.results().into_iter().map(|it| it.target).collect();
    assert!(!answers(&rows[0]) && rows.get(1).is_some_and(|t| matches!(t, Target::Mod(m) if m.starts_with("folder:keep:"))), "{rows:?}");
    type_str(&mut rt, " “hut");
    let first = rt.state.results().into_iter().next().map(|it| it.target);
    assert!(matches!(&first, Some(Target::Mod(m)) if m.starts_with("folder:keep:")), "{first:?}");
    press(&mut rt, Key::Escape, false);
    press(&mut rt, Key::Escape, false);

    // "archive transit" finds the row titled Let go of “Transit”.
    press(&mut rt, Key::Command('t'), true);
    type_str(&mut rt, "archive transit");
    let titles: Vec<String> = rt.state.results().into_iter().map(|it| it.title).collect();
    assert!(titles.iter().any(|t| t == "Let go of “Transit”"), "{titles:?}");
    press(&mut rt, Key::Escape, false);
    press(&mut rt, Key::Escape, false);

    // Its own command keeps the waiting folder, from a tab in another folder.
    let mut tx = rune::Tx::default();
    rt.state.run(lointain_core::commands::Action::KeepWaitingFolder, &mut tx);
    frames(&mut rt);
    assert_eq!(rt.state.b.current().folder(a).map(|f| (f.section, f.owner.is_none())), Some((Section::Kept, true)));
    assert_eq!(rt.state.b.current().folder(transit).map(|f| f.section), Some(Section::Regular), "the active tab's folder is untouched");

    // Let go of Transit, a page title changes elsewhere, and Undo still brings it back.
    rt.state.let_go_folder(transit);
    let other = rt.state.b.new_tab(rt.state.b.active_space, "https://later.example").unwrap();
    rt.state.b.tab_mut(other).unwrap().title = "Later".into();
    assert!(rt.state.can_undo_move(), "the let-go Undo survives later changes");
    rt.state.undo_move();
    let back = rt.state.b.current().folders.iter().find(|f| f.name == "Transit").expect("Transit back");
    assert_eq!(rt.state.b.tab(back.tabs[0]).unwrap().url, "https://mine.example");
}

/// A page in an agent's running folder that opens a tab (a `target=_blank` link the agent
/// clicked) opens it into that folder, out of view: the person's tab and space stay, and the
/// agent's token reaches the new tab (judge round 4, F1). A Lointain or Chromium page is dropped.
#[test]
fn a_tab_opened_by_an_agents_page_lands_in_its_folder_out_of_view() {
    let mut f = FolderId(0);
    let mut from = TabId(0);
    let mut mine = TabId(0);
    let (mut rt, replay) = harness(|s| {
        let sp = s.b.active_space;
        mine = open_tab(s, sp, "https://mine.example", "Mine");
        let (fid, tabs) = agent_folder(s, "Research", false);
        (f, from) = (fid, tabs[0]);
        s.b.select_tab(mine).unwrap();
    });
    let token = rt.state.runs.start(f, &[7; 32]);
    let space = rt.state.b.active_space;
    replay.borrow_mut().deliver(lointain_engine::Event::OpenTab { from: from.0, url: "https://popup.example/".into(), foreground: true, private: false });
    replay.borrow_mut().deliver(lointain_engine::Event::OpenTab { from: from.0, url: "chrome://settings".into(), foreground: true, private: false });
    frames(&mut rt);
    assert_eq!((rt.state.b.active_space, rt.state.b.current().active), (space, Some(mine)), "the person's tab and space stay");
    let folder = rt.state.b.current().folder(f).unwrap();
    assert_eq!(folder.tabs.len(), 3, "the popup joined the agent's folder, the chrome:// page did not");
    let popup = *folder.tabs.last().unwrap();
    assert_eq!(rt.state.b.tab(popup).unwrap().url, "https://popup.example/");
    assert!(rt.state.runs.reaches_tab(&token, popup, &rt.state.b), "its page opened it: the run may drive it");
    // On the agent's tab the person is looking at, what they open is theirs: it goes where
    // anything they open goes, not hidden in the agent's folder (fresh review, m5).
    rt.state.select(from);
    frames(&mut rt);
    replay.borrow_mut().deliver(lointain_engine::Event::OpenTab { from: from.0, url: "https://mine-too.example/".into(), foreground: true, private: false });
    frames(&mut rt);
    assert_eq!(rt.state.b.current().folder(f).unwrap().tabs.len(), 3, "not into the agent's folder");
    let opened = rt.state.b.current().active.unwrap();
    assert_eq!(rt.state.b.tab(opened).unwrap().url, "https://mine-too.example/");
    assert!(rt.state.b.current().folder_of(opened).is_none());
    // Once the run is handed back, the page's tabs open as anyone's would.
    let sp = rt.state.b.active_space;
    rt.state.b.hand_back_folder(sp, f).unwrap();
    replay.borrow_mut().deliver(lointain_engine::Event::OpenTab { from: from.0, url: "https://after.example/".into(), foreground: true, private: false });
    frames(&mut rt);
    assert_eq!(rt.state.b.current().folder(f).unwrap().tabs.len(), 3);
}

/// Letting go of (or archiving) a folder whose agent is still working ends the run first: Undo
/// and Restore bring the folder back waiting for the person, never as a run with no agent
/// behind it (judge round 4, F4).
#[test]
fn undo_or_restore_of_a_running_agents_folder_brings_it_back_handed_back() {
    let mut f = FolderId(0);
    let (mut rt, _) = harness(|s| {
        f = agent_folder(s, "Research", false).0;
    });
    rt.state.let_go_folder(f);
    frames(&mut rt);
    assert!(rt.state.b.current().folders.iter().all(|x| x.name != "Research"));
    rt.state.undo_move();
    frames(&mut rt);
    let back = rt.state.b.current().folders.iter().find(|x| x.name == "Research").expect("back");
    assert!(back.owner.as_ref().is_some_and(|o| o.done), "back handed back: {:?}", back.owner);
    // A fresh run, archived while still going.
    let sp = rt.state.b.active_space;
    let g = rt.state.b.create_agent_folder(sp, "Second", "claude").unwrap();
    rt.state.b.new_tab_in_folder(sp, g, "https://c.example").unwrap();
    rt.state.let_go_folder(g);
    let archived = rt.state.b.archived_folders.last().expect("archived");
    assert!(archived.folder.owner.as_ref().is_some_and(|o| o.done), "archived handed back");
}

/// Enter on an everyday word, or on part of a verb, never keeps or lets go of a waiting folder,
/// through its rows or the two waiting-folder commands (fresh review, blocker).
#[test]
fn enter_on_everyday_words_never_answers_a_waiting_folder() {
    for q in ["folder", "agent", "waiting", "answer", "let", "le", "let g", "kee"] {
        let mut a = FolderId(0);
        let (mut rt, _) = harness(|s| {
            let sp = s.b.active_space;
            let mine = open_tab(s, sp, "https://mine.example", "Mine");
            a = agent_folder(s, "Hut availability", true).0;
            s.b.select_tab(mine).unwrap();
        });
        press(&mut rt, Key::Command('t'), true);
        type_str(&mut rt, q);
        press(&mut rt, Key::Enter, false);
        frames(&mut rt);
        let f = rt.state.b.space(rt.state.b.spaces[0].id).and_then(|sp| sp.folder(a));
        assert!(f.is_some_and(|f| f.section == Section::Regular && f.owner.as_ref().is_some_and(|o| o.done)), "{q:?} + Enter answered the waiting folder");
    }
}

/// With the active tab inside the waiting folder, no everyday word answers the folder through
/// the active folder's own commands either (Keep this folder's hidden "adopt", Let go, Archive,
/// Close all, Move to regular tabs…): Enter leaves it waiting (final review, M1).
#[test]
fn enter_inside_a_waiting_folder_never_answers_it() {
    let words = [
        "adopt", "folder", "agent", "group", "close", "close all", "all", "archive", "stow", "hide", "release", "unkeep", "regular", "tabs", "split", "pair",
        "duplicate", "copy", "clone", "remove", "discard", "preserve", "bookmark", "save", "links", "waiting", "answer", "let", "kee", "move",
    ];
    for q in words {
        let mut a = FolderId(0);
        let (mut rt, _) = harness(|s| {
            let (fid, tabs) = agent_folder(s, "Hut availability", true);
            a = fid;
            s.b.select_tab(tabs[0]).unwrap();
        });
        press(&mut rt, Key::Command('t'), true);
        type_str(&mut rt, q);
        let first = rt.state.results().into_iter().next().map(|it| (it.title, it.target));
        press(&mut rt, Key::Enter, false);
        frames(&mut rt);
        let f = rt.state.b.spaces.iter().find_map(|sp| sp.folder(a));
        assert!(
            f.is_some_and(|f| f.section == Section::Regular && f.owner.as_ref().is_some_and(|o| o.done)) && rt.state.b.archived_folders.is_empty(),
            "{q:?} + Enter answered the waiting folder (first row {first:?})"
        );
    }
}

/// "keep" with the active tab inside the waiting folder offers its Keep once (final review, n6).
#[test]
fn keep_inside_a_waiting_folder_offers_its_keep_once() {
    let (mut rt, _) = harness(|s| {
        let (_, tabs) = agent_folder(s, "Hut availability", true);
        s.b.select_tab(tabs[0]).unwrap();
    });
    press(&mut rt, Key::Command('t'), true);
    type_str(&mut rt, "keep");
    let titles: Vec<String> = rt.state.results().into_iter().map(|it| it.title).collect();
    assert_eq!(titles.iter().filter(|t| *t == "Keep “Hut availability”").count(), 1, "{titles:?}");
}

/// A running agent's tabs never sleep, by "Put to sleep", "Sleep other tabs" or the timer: the
/// agent is driving them. Handed back, the usual rules apply (final review, m5).
#[test]
fn a_running_agents_tabs_never_sleep() {
    let mut agent_tabs = vec![];
    let mut other = TabId(0);
    let mut f = FolderId(0);
    let (mut rt, _) = harness(|s| {
        let sp = s.b.active_space;
        other = open_tab(s, sp, "https://other.example", "Other");
        let mine = open_tab(s, sp, "https://mine.example", "Mine");
        (f, agent_tabs) = agent_folder(s, "Research", false);
        s.b.select_tab(mine).unwrap();
    });
    for &t in &agent_tabs {
        assert!(!lointain::sleep::can_sleep(&rt.state, t), "a running agent's tab");
    }
    assert!(lointain::sleep::can_sleep(&rt.state, other), "the person's other tab can");
    assert_eq!(lointain::sleep::others(&rt.state), vec![other], "Sleep other tabs leaves the agent's tabs");
    assert!(!rt.state.sleep_tab(agent_tabs[0], 1.0));
    let sp = rt.state.b.active_space;
    rt.state.b.hand_back_folder(sp, f).unwrap();
    assert!(agent_tabs.iter().all(|&t| lointain::sleep::can_sleep(&rt.state, t)), "handed back: the usual rules");
}

/// Folders and #77's cookie jars, where they meet (merge of main at 9bd962c):
/// - an agent run's tabs are made in their Space's jar;
/// - a running agent's folder cannot move to another Space (its pages would reload mid-run under
///   other sign-ins); handed back, it moves through the jar move (the busy question, the queue);
/// - a folder archived and restored, or a Space archived and restored, keeps jar semantics: its
///   tabs live in the jar of the Space they land in.
#[test]
fn agent_runs_and_folders_follow_the_spaces_cookie_jars() {
    use lointain_core::cli::{FolderCmd, IpcRequest, TabInfo};
    let (mut rt, replay) = harness(|_| {});
    let personal = rt.state.b.active_space;
    let work = rt.state.b.spaces.iter().find(|s| s.id != personal && !s.private).unwrap().id;
    let work_name = rt.state.b.space(work).unwrap().name.clone();
    let (pjar, wjar) = (rt.state.b.space_jar(personal).unwrap(), rt.state.b.space_jar(work).unwrap());
    assert_ne!(pjar, wjar, "two Spaces, two jars");
    let mut tx = rune::Tx::default();
    // A run in Work: its tab's page is made in Work's jar.
    let cmd = FolderCmd::New { name: "Research".into(), agent: Some("claude".into()), space: Some(work_name), kept: false };
    let data = lointain::ipc::handle_sync_request(&mut rt.state, &mut tx, IpcRequest::Folder { cmd }).0.data.unwrap();
    let f = FolderId(data["id"].as_u64().unwrap());
    let token = data["token"].as_str().unwrap().to_string();
    let open = IpcRequest::AsAgent { token: token.clone().into(), req: Box::new(IpcRequest::Folder { cmd: FolderCmd::Open { url: "https://r.example/".into() } }) };
    let t: TabInfo = serde_json::from_value(lointain::ipc::answer_now(&mut rt.state, &mut tx, open).0.unwrap().data.unwrap()).unwrap();
    let made = replay.borrow().sent.iter().find_map(|c| match c {
        Command::CreateTab { tab, jar, .. } if *tab == t.id => Some(*jar),
        _ => None,
    });
    assert_eq!(made, Some(wjar.0), "the agent's page lives in its Space's jar");
    assert_eq!(rt.state.b.tab_jar(TabId(t.id)), Some(wjar));

    // Running: it stays in Work, by the menu's move and by a drop on Personal's dot.
    rt.state.move_folder_to_space(f, personal);
    assert_eq!(rt.state.b.folder_space(f), Some(work));
    assert!(rt.state.visible_toast().is_some_and(|t| t.message.contains("stays in this Space")), "{:?}", rt.state.visible_toast());
    rt.state.switch_space(work);
    rt.state.drop_folder(f, lointain::drag::Spot::Space(personal));
    assert_eq!(rt.state.b.folder_space(f), Some(work), "a drop on another Space's dot is refused too");
    assert!(rt.state.pending_move.is_none() && rt.state.queued_moves.is_empty(), "nothing held or queued");

    // Handed back, it moves through the jar move: its page is asked whether it is busy first.
    let done = IpcRequest::AsAgent { token: token.into(), req: Box::new(IpcRequest::Folder { cmd: FolderCmd::Done }) };
    assert!(lointain::ipc::answer_now(&mut rt.state, &mut tx, done).0.unwrap().ok);
    let before = replay.borrow().sent.len();
    rt.state.move_folder_to_space(f, personal);
    let asked = replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::AskBusy { tab, .. } if *tab == t.id));
    assert!(asked && rt.state.pending_move.is_some(), "the jar move asks the page first");
}

/// Archiving keeps jar semantics: a folder archived from Work comes back into Work's jar, and
/// a Space archived and restored keeps its jar, with its folder's tabs in it.
#[test]
fn archived_folders_and_spaces_keep_their_jars() {
    let work = std::cell::Cell::new(SpaceId(0));
    let f = std::cell::Cell::new(FolderId(0));
    let (mut rt, _) = harness(|s| {
        let w = s.b.spaces.iter().find(|x| x.id != s.b.active_space && !x.private).unwrap().id;
        work.set(w);
        let fid = s.b.create_agent_folder(w, "Research", "claude").unwrap();
        s.b.new_tab_in_folder(w, fid, "https://r.example").unwrap();
        f.set(fid);
    });
    let wjar = rt.state.b.space_jar(work.get()).unwrap();
    rt.state.let_go_folder(f.get());
    let id = rt.state.b.archived_folders.last().unwrap().id;
    rt.state.restore_archived_folder(id);
    let back = rt.state.b.space(work.get()).unwrap().folders.iter().find(|x| x.name == "Research").expect("back in Work");
    assert!(back.tabs.iter().all(|&t| rt.state.b.tab_jar(t) == Some(wjar)), "its tabs in Work's jar");
    assert!(back.owner.as_ref().is_some_and(|o| o.done), "and waiting, not running");
    rt.state.archive_space(work.get());
    frames(&mut rt);
    let aid = rt.state.b.archived.last().unwrap().id;
    rt.state.restore_archived_space(aid);
    frames(&mut rt);
    let sp = rt.state.b.spaces.iter().find(|s| s.folders.iter().any(|x| x.name == "Research")).expect("restored");
    assert_eq!(sp.jar, wjar, "the Space keeps its jar");
    let tabs = &sp.folders.iter().find(|x| x.name == "Research").unwrap().tabs;
    assert!(tabs.iter().all(|&t| rt.state.b.tab_jar(t) == Some(wjar)));
}

// ---- The keys for keeping and letting go --------------------------------------------------------

/// ⌃ with a letter, as macOS sends it to a Lointain window.
fn ctrl(c: char) -> KeyEvent {
    KeyEvent { key: Key::Text(c.to_string()), mods: Mods { ctrl: true, ..Mods::default() } }
}

/// A press held long enough to repeat three times.
fn hold_down(rt: &mut Runtime<State>, ev: KeyEvent) {
    rt.key(ev.clone());
    for _ in 0..3 {
        rt.repeat_key(ev.clone());
    }
    frames(rt);
}

/// Two folders of one loose tab's Space: "Trip" (two tabs, the first on screen) and "Work notes".
fn two_folders() -> (Runtime<State>, FolderId, FolderId, TabId) {
    let (mut trip, mut notes, mut loose) = (FolderId(0), FolderId(0), TabId(0));
    let (rt, _) = harness(|s| {
        let sp = s.b.active_space;
        loose = open_tab(s, sp, "https://loose.example", "Loose");
        let t: Vec<TabId> = ["https://a.example", "https://b.example", "https://c.example"].map(|u| open_tab(s, sp, u, u)).to_vec();
        trip = s.b.create_folder(sp, "Trip", Section::Regular, &t[..2]).unwrap();
        notes = s.b.create_folder(sp, "Work notes", Section::Regular, &t[2..]).unwrap();
        s.b.select_tab(t[0]).unwrap();
    });
    (rt, trip, notes, loose)
}

/// ⌘ acts on the tab, ⌃ on its folder, ⇧⌘ on the Space; each once, however long it is held.
#[test]
fn the_keep_and_let_go_keys_act_once_on_the_tab_its_folder_and_the_space() {
    let (mut rt, trip, notes, loose) = two_folders();
    let section = |rt: &Runtime<State>, f: FolderId| rt.state.b.current().folder(f).map(|f| f.section);
    hold_down(&mut rt, ctrl('d'));
    assert_eq!((section(&rt, trip), section(&rt, notes)), (Some(Section::Kept), Some(Section::Regular)));
    hold_down(&mut rt, ctrl('d'));
    assert_eq!(section(&rt, trip), Some(Section::Regular), "a toggle");

    hold_down(&mut rt, ctrl('w'));
    assert_eq!((section(&rt, trip), section(&rt, notes)), (None, Some(Section::Regular)), "one folder, not the next one too");
    assert_eq!(rt.state.visible_toast().map(|t| t.message.clone()).as_deref(), Some("Let go of “Trip”"));
    rt.state.undo_move();
    assert!(rt.state.b.current().folders.iter().any(|f| f.name == "Trip"), "with Undo");

    // A loose tab: the folder keys say so and touch nothing.
    rt.state.b.select_tab(loose).unwrap();
    let before = rt.state.b.clone();
    for c in ['d', 'w'] {
        rt.key(ctrl(c));
        frames(&mut rt);
        assert_eq!(rt.state.b, before);
        assert_eq!(rt.state.visible_toast().map(|t| t.message.clone()).as_deref(), Some("This tab is not in a folder"));
    }
    let kept = |rt: &Runtime<State>| rt.state.b.current().tab_kind(loose) == Some(TabKind::Kept);
    hold_down(&mut rt, cmd('d'));
    assert!(kept(&rt));
    hold_down(&mut rt, cmd('d'));
    assert!(!kept(&rt), "a toggle");

    // ⇧⌘W asks. Nothing goes until the answer, and no key acts under the question.
    let spaces = rt.state.b.spaces.len();
    hold_down(&mut rt, cmd_shift('w'));
    assert!(matches!(rt.state.confirm, Some(lointain::confirm::SpaceConfirm::Archive { .. })));
    let asked = rt.state.b.clone();
    rt.key(cmd('d'));
    rt.key(ctrl('w'));
    frames(&mut rt);
    assert_eq!((rt.state.b.spaces.len(), &rt.state.b), (spaces, &asked));
}

/// While someone types in one of Lointain's own fields, ⌃D deletes forward and none of the three
/// keys touches a tab or a folder.
#[test]
fn the_page_first_keys_are_left_to_lointains_own_text_fields() {
    let (mut rt, ..) = two_folders();
    let before = rt.state.b.clone();
    let three = |rt: &mut Runtime<State>| {
        for ev in [ctrl('d'), ctrl('w'), cmd('d')] {
            rt.key(ev);
            frames(rt);
        }
    };
    // The bar.
    press(&mut rt, Key::Command('t'), true);
    type_str(&mut rt, "one");
    press(&mut rt, Key::Left, false);
    press(&mut rt, Key::Left, false);
    three(&mut rt);
    assert!(rt.state.bar.open);
    // ⌃D is macOS's own editing key: Rune leaves it alone elsewhere.
    let left = if cfg!(target_os = "macos") { "oe" } else { "one" };
    assert_eq!(rt.state.bar.query.text, left, "⌃D deleted the next letter, the others nothing");
    press(&mut rt, Key::Escape, false);
    // Find in page.
    press(&mut rt, Key::Command('f'), true);
    type_str(&mut rt, "xy");
    three(&mut rt);
    assert_eq!(rt.state.bar.query.text, "xy");
    press(&mut rt, Key::Escape, false);
    assert_eq!(rt.state.b, before);
    // Renaming a folder.
    let trip = rt.state.b.current().folders[0].id;
    right_click(&mut rt, &format!("folder-{}", trip.0));
    click_text(&mut rt, "Rename folder");
    three(&mut rt);
    assert!(rt.state.folder_editor.is_some());
    press(&mut rt, Key::Escape, false);
    assert_eq!(rt.state.b, before);
    // Settings' search.
    press(&mut rt, Key::Command(','), true);
    frames(&mut rt);
    let before = rt.state.b.clone();
    three(&mut rt);
    assert_eq!(rt.state.b, before);
}

/// The menus show each key where it acts: the folder keys on the current tab's folder only.
#[test]
fn the_menus_show_the_keep_and_let_go_keys_where_they_act() {
    let (mut rt, trip, notes, _) = two_folders();
    let shown = |rt: &mut Runtime<State>, on: &str| {
        right_click(rt, on);
        let texts = texts_in(rt, "tab-menu");
        press(rt, Key::Escape, false);
        texts
    };
    let has = |texts: &[String], t: &str| texts.iter().any(|x| x == t);
    let mine = shown(&mut rt, &format!("folder-{}", trip.0));
    assert!(has(&mine, "⌃D") && has(&mine, "⌃W"), "{mine:?}");
    let other = shown(&mut rt, &format!("folder-{}", notes.0));
    assert!(!has(&other, "⌃D") && !has(&other, "⌃W") && has(&other, "1 tab"), "{other:?}");
    let tab = rt.state.b.current().active.unwrap();
    let tab = shown(&mut rt, &format!("tab-{}", tab.0));
    assert!(has(&tab, "⌘D"), "{tab:?}");
    // Kept, the check does not hide the key that undoes it.
    rt.key(ctrl('d'));
    frames(&mut rt);
    let kept = shown(&mut rt, &format!("folder-{}", trip.0));
    assert!(has(&kept, "⌃D"), "{kept:?}");
}
