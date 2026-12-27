//! The sidebar's one list: kept rows, New tab, the folders and the loose tabs share one scroll at
//! every height, under a Space name, address and footer that stay put.

use lointain::SCENES;
use lointain::drag::Spot;
use lointain::state::State;
use lointain::tab_menu::MenuTarget;
use lointain_core::{Section, TabId};
use rune::Runtime;

use crate::common::*;

const SHORT: (f32, f32) = (1000.0, 640.0);

fn scene(name: &str, size: (f32, f32), tweak: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut rt = main_runtime(
        |s| {
            SCENES.iter().find(|(n, _)| *n == name).expect("scene").1(s);
            tweak(s);
        },
        size,
    );
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
    }
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rect_of(rt, key).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn mid(r: [f32; 4]) -> (f32, f32) {
    (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5)
}

fn offset(rt: &Runtime<State>) -> f64 {
    rt.scroll_offset_f64("sidebar-scroll").expect("the list scrolls").1
}

/// Scrolls the list by `dy` (down is positive) with the pointer over its middle.
fn scroll(rt: &mut Runtime<State>, dy: f32) {
    let (x, y) = mid(rect(rt, "sidebar-scroll"));
    rt.pointer_move(x, y);
    rt.wheel(x, y, -dy);
    settle(rt);
}

fn lift(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = mid(rect(rt, key));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    for i in 1..=4 {
        rt.pointer_move(x + 3.0 * i as f32, y);
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.drag.is_some(), "{key} is lifted");
}

fn over(rt: &Runtime<State>) -> Option<Spot> {
    rt.state.drag.and_then(|d| d.over)
}

fn title(s: &State, title: &str) -> TabId {
    s.b.tabs.values().find(|t| t.title == title).unwrap_or_else(|| panic!("no tab {title}")).id
}

fn folder_key(s: &State, name: &str) -> String {
    format!("folder-{}", s.b.current().folders.iter().find(|f| f.name == name).unwrap().id.0)
}

/// At every height each section is as tall as its rows, and every row can be scrolled wholly into
/// the one viewport: no folder is cut by a box of its own. The rest of the sidebar never moves.
#[test]
fn no_folder_is_clipped_by_a_box_of_its_own() {
    for h in [480.0, 560.0, 640.0, 720.0, 860.0, 1100.0] {
        let mut rt = scene("folders-agent", (1000.0, h), |_| {});
        let view = rect(&rt, "sidebar-scroll");
        let still = ["address", "space-title", "spaces"].map(|k| (k, rect_of(&rt, k)));
        for zone in ["kept-zone", "regular-folders", "tab-list"] {
            assert_eq!(rt.scroll_max_f64(zone), rt.scroll_max_f64("sidebar-scroll"), "{h}: {zone} has no scroll of its own");
        }
        // Every row of the Space, as the list draws them.
        let rows: Vec<String> = {
            let sp = rt.state.b.current();
            let folders = sp.folders.iter().flat_map(|f| {
                let tabs = if f.open { f.tabs.clone() } else { vec![] };
                std::iter::once(format!("folder-{}", f.id.0)).chain(tabs.into_iter().map(|t| format!("tab-{}", t.0)))
            });
            sp.kept.iter().chain(&sp.tabs).map(|t| format!("tab-{}", t.0)).chain(folders).collect()
        };
        assert!(rows.len() >= 11, "the scene fills the list: {rows:?}");
        let max = rt.scroll_max_f64("sidebar-scroll").unwrap().1;
        assert_eq!(max > 0.5, h < 860.0, "{h}: scrolls only when it does not fit ({max})");
        for key in &rows {
            rt.update(|_, tx| tx.scroll_into_view(key.clone()));
            settle(&mut rt);
            let r = rect(&rt, key);
            assert!(r[3] >= 33.5, "{h}: {key} is squeezed to {}", r[3]);
            assert!(r[1] >= view[1] - 0.5 && r[1] + r[3] <= view[1] + view[3] + 0.5, "{h}: {key} {r:?} is cut by {view:?}");
        }
        for (k, was) in still {
            assert_eq!(rect_of(&rt, k), was, "{h}: {k} stays put");
        }
    }
}

/// Changing tab from the keyboard, opening a tab and a window made shorter each bring the tab you
/// are on into view, clear of the faded edges, wherever it is in the list.
#[test]
fn the_tab_you_are_on_is_scrolled_into_view() {
    let in_view = |rt: &Runtime<State>| {
        let id = rt.state.b.current().active.unwrap();
        let (r, v) = (rect(rt, &format!("tab-{}", id.0)), rect(rt, "sidebar-scroll"));
        let max = rt.scroll_max_f64("sidebar-scroll").unwrap().1;
        let top = if offset(rt) > 0.5 { 16.0 } else { 0.0 };
        let bottom = if max - offset(rt) > 0.5 { 16.0 } else { 0.0 };
        assert!(r[1] >= v[1] + top - 1.0 && r[1] + r[3] <= v[1] + v[3] - bottom + 1.0, "{id:?} {r:?} in {v:?}");
    };
    let mut rt = scene("folders-agent-short", SHORT, |_| {});
    assert!(offset(&rt) > 0.5, "the agent's last tab is below the fold: the list came to it");
    in_view(&rt);
    for t in ["Walking the ridgeline", "Averau · full", "Rifugio Lagazuoi"] {
        let id = title(&rt.state, t);
        rt.update(|s, _| s.b.select_tab(id).unwrap());
        settle(&mut rt);
        in_view(&rt);
    }
    rt.update(|s, _| {
        s.open_tab("https://example.org/new");
    });
    settle(&mut rt);
    in_view(&rt);

    let mut rt = scene("folders-agent-short", (1000.0, 1100.0), |_| {});
    assert_eq!(offset(&rt), 0.0);
    rt.set_viewport((1000.0, 560.0), 1.0);
    settle(&mut rt);
    in_view(&rt);
}

/// Each Space's list opens at its top, however far the last one was scrolled.
#[test]
fn another_space_opens_at_its_top() {
    let mut rt = scene("folders-agent", SHORT, |s| {
        let home = s.b.active_space;
        let other = s.b.spaces.iter().find(|sp| sp.id != home).unwrap().id;
        for i in 0..30 {
            s.b.new_tab(other, &format!("https://example.org/{i}")).unwrap();
        }
        let first = s.b.space(other).unwrap().tabs[0];
        s.b.spaces.iter_mut().find(|sp| sp.id == other).unwrap().active = Some(first);
        s.b.active_space = home;
    });
    let home = rt.state.b.active_space;
    scroll(&mut rt, 400.0);
    assert!(offset(&rt) > 50.0);
    let other = rt.state.b.spaces.iter().find(|sp| sp.id != home).unwrap().id;
    rt.update(|s, _| s.switch_space(other));
    settle(&mut rt);
    assert!(rt.scroll_max_f64("sidebar-scroll").unwrap().1 > 400.0);
    assert_eq!(offset(&rt), 0.0);
}

/// A tab dragged from the bottom of the list reaches the kept rows at its top: held near the
/// upper edge, the one list scrolls under the hand, and the drop lands where it shows.
#[test]
fn a_drag_held_near_an_edge_scrolls_to_every_section() {
    let mut rt = scene("folders-agent", SHORT, |_| {});
    scroll(&mut rt, 1000.0);
    let start = offset(&rt);
    assert!(start > 50.0);
    let id = title(&rt.state, "Cortina d'Ampezzo");
    lift(&mut rt, &format!("tab-{}", id.0));
    let v = rect(&rt, "sidebar-scroll");
    // Held in the upper edge until the list stops.
    rt.pointer_move(v[0] + 100.0, v[1] + 6.0);
    settle(&mut rt);
    settle(&mut rt);
    assert_eq!(offset(&rt), 0.0, "the list scrolled up under the hand");
    let kept = rt.state.b.current().kept[0];
    let r = rect(&rt, &format!("tab-{}", kept.0));
    let at = (r[0] + 100.0, r[1] + 3.0);
    rt.pointer_move(at.0, at.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(over(&rt), Some(Spot::KeptGap(0)));
    rt.pointer_up(at.0, at.1);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().kept[0], id);

    // And down again: from the kept rows to the loose tabs under the folders.
    lift(&mut rt, &format!("tab-{}", id.0));
    rt.pointer_move(v[0] + 100.0, v[1] + v[3] - 6.0);
    settle(&mut rt);
    settle(&mut rt);
    let max = rt.scroll_max_f64("sidebar-scroll").unwrap().1;
    assert!(offset(&rt) >= max - 1.0, "the list scrolled down: {} of {max}", offset(&rt));
    // (The agent's folder is under them, at the list's foot.)
    let list = rect(&rt, "tab-list");
    let end = (v[0] + 100.0, list[1] + list[3] - 3.0);
    rt.pointer_move(end.0, end.1);
    rt.frame(1.0 / 60.0);
    assert!(matches!(over(&rt), Some(Spot::Gap { pinned: false, .. })), "{:?}", over(&rt));
    rt.pointer_up(end.0, end.1);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs.last(), Some(&id));
}

/// In a Space that keeps nothing there is no kept row to drop a tab by: the New tab row is the place
/// for it while a tab is held, where it stood, and the first row's upper half is still the top.
#[test]
fn the_first_tab_is_kept_by_dragging_it() {
    let mut rt = scene("demo", (1280.0, 900.0), |s| {
        let work = s.b.spaces[1].id;
        s.b.switch_space(work).unwrap();
    });
    assert!(!rt.state.b.current().has_kept_content());
    let tabs = rt.state.b.current().tabs.clone();
    let before = rect(&rt, "new-tab");
    lift(&mut rt, &format!("tab-{}", tabs[1].0));
    assert_eq!(rect(&rt, "new-tab"), before, "nothing moves as the drag begins");
    let first = rect(&rt, &format!("tab-{}", tabs[0].0));
    rt.pointer_move(first[0] + 100.0, first[1] + 3.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(over(&rt), Some(Spot::Gap { pinned: false, gap: 0 }));
    let at = mid(before);
    rt.pointer_move(at.0, at.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(over(&rt), Some(Spot::KeptGap(0)));
    assert!(texts_in(&rt, "new-tab").contains(&"Drop to keep in this Space".to_string()));
    rt.pointer_up(at.0, at.1);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().kept, [tabs[1]]);
    assert_eq!(texts_in(&rt, "new-tab")[0], "New tab", "the row is itself again");
}

/// The wheel turned while a tab is held: the mark follows the rows under the still hand, in the
/// folders as in the loose tabs, and the drop lands on it.
#[test]
fn the_wheel_moves_the_drop_mark_across_sections() {
    let mut rt = scene("folders-agent", SHORT, |_| {});
    scroll(&mut rt, 1000.0);
    let id = title(&rt.state, "Cortina d'Ampezzo");
    lift(&mut rt, &format!("tab-{}", id.0));
    let (x, y) = mid(rect(&rt, "sidebar-scroll"));
    rt.pointer_move(x, y);
    settle(&mut rt);
    let mut seen = vec![over(&rt)];
    for _ in 0..6 {
        rt.wheel(x, y, 60.0);
        settle(&mut rt);
        let shown = over(&rt);
        // The same point, asked afresh by a move there: the mark was already right.
        rt.pointer_move(x + 1.0, y);
        rt.frame(1.0 / 60.0);
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(over(&rt), shown, "at scroll {}", offset(&rt));
        seen.push(shown);
    }
    seen.dedup();
    assert!(seen.len() >= 3, "the rows moved under the hand: {seen:?}");
}

/// The empty space under the loose tabs, down to the footer, still takes a drop and a secondary
/// click; each section keeps its own menu.
#[test]
fn empty_space_and_each_section_keep_their_drop_and_menu() {
    let mut rt = scene("folders-agent", (1000.0, 1100.0), |_| {});
    let v = rect(&rt, "sidebar-scroll");
    let list = rect(&rt, "tab-list");
    let low = (v[0] + 100.0, list[1] + list[3] - 4.0);
    let id = title(&rt.state, "Averau · full");
    lift(&mut rt, &format!("tab-{}", id.0));
    rt.pointer_move(low.0, low.1);
    settle(&mut rt);
    let n = rt.state.b.current().tabs.len();
    assert_eq!(over(&rt), Some(Spot::Gap { pinned: false, gap: n }));
    rt.pointer_up(low.0, low.1);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs.last(), Some(&id), "out of the folder, at the end of the loose tabs");

    let menu_at = |rt: &mut Runtime<State>, x: f32, y: f32| {
        rt.pointer_move(x, y);
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(1.0 / 60.0);
        let t = rt.state.tab_menu.as_ref().map(|m| m.target);
        rt.update(|s, _| s.tab_menu = None);
        rt.frame(1.0 / 60.0);
        t
    };
    assert_eq!(menu_at(&mut rt, low.0, low.1), Some(MenuTarget::Sidebar(Some(Section::Regular))));
    let huts = mid(rect(&rt, &folder_key(&rt.state, "Huts")));
    assert!(matches!(menu_at(&mut rt, huts.0, huts.1), Some(MenuTarget::Folder(_))));
    // The hairline of padding over the first kept row is the section's own.
    let kept = rect(&rt, "kept-zone");
    assert_eq!(menu_at(&mut rt, kept[0] + 100.0, kept[1] + 0.4), Some(MenuTarget::Sidebar(Some(Section::Kept))));
}

#[test]
fn downloads_open_leaves_the_active_tab_in_view_clear_of_the_fade() {
    for size in [COMPACT, STANDARD] {
        let rt = settled_scene("toast-light-error", size);
        let els = rt.elements();
        let list = maybe_el(&els, "sidebar-scroll").expect("the sidebar's list").rect;
        let active = rt.state.b.current().active.expect("active tab");
        let row = maybe_el(&els, &format!("tab-{}", active.0)).expect("active row").rect;
        let offset = rt.scroll_offset_f64("sidebar-scroll").map_or(0.0, |o| o.1);
        let max = rt.scroll_max_f64("sidebar-scroll").map_or(0.0, |m| m.1);
        // Rows hidden above or below leave under a 16pt fade: the tab you are on stays out of it.
        let top = if offset > 0.5 { 16.0 } else { 0.0 };
        let bottom = if max - offset > 0.5 { 16.0 } else { 0.0 };
        assert!(
            row[1] >= list[1] + top - 1.0 && row[1] + row[3] <= list[1] + list[3] - bottom + 1.0,
            "{size:?}: active row {row:?} not clear in the list {list:?} (scrolled {offset} of {max})"
        );
        if size == COMPACT {
            assert!(max > 0.5, "720×480: the list overflows");
        }
    }
}
