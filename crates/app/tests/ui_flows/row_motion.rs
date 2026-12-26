//! How the sidebar's rows move (`view/row_motion.rs`): the row that changed goes first, the rows
//! under it follow a beat apart, and none of them fades.

use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::{Browser, FolderId, Section, TabId};
use lointain_engine::Event;
use lointain_engine::seam::{Replay, Step, World};
use rune::{App, ElementInfo, Env, Runtime};

use crate::common::rect_of;

const FRAME: f64 = 1.0 / 60.0;

/// Loose tabs `a` to `d`, over a folder `Transit` of two; `a` is on screen.
struct Rows {
    rt: Runtime<State>,
    loose: Vec<TabId>,
    folder: FolderId,
}

fn rows(reduced_motion: bool) -> Rows {
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    replay.borrow_mut().world = World::default();
    let name = std::thread::current().name().unwrap_or("rows").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(dir, Config::default(), Theme::default_theme(), Browser::first_run(&Config::default().spaces), vec![], Default::default(), engine);
    s.bar_inline = true;
    let sp = s.b.active_space;
    let mut open = |title: &str| {
        let id = s.b.new_tab(sp, &format!("https://{title}.example/")).unwrap();
        let t = s.b.tab_mut(id).unwrap();
        (t.title, t.loading) = (title.into(), false);
        id
    };
    let loose: Vec<TabId> = ["a", "b", "c", "d"].map(&mut open).to_vec();
    let inside = ["bus", "train"].map(&mut open);
    let folder = s.b.create_folder(sp, "Transit", Section::Regular, &inside).unwrap();
    s.b.select_tab(loose[0]).unwrap();
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 900.0), Env::new(true, 1.0));
    rt.set_system_reduced_motion(reduced_motion);
    for _ in 0..60 {
        rt.frame(FRAME);
    }
    Rows { rt, loose, folder }
}

fn tab(id: TabId) -> String {
    format!("tab-{}", id.0)
}

fn y(rt: &Runtime<State>, id: TabId) -> f32 {
    rect_of(rt, &tab(id)).unwrap_or_else(|| panic!("tab {} is not drawn", id.0))[1]
}

fn leaving(rt: &Runtime<State>, key: &str) -> Option<ElementInfo> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && e.exiting)
}

/// Runs the change and then `n` frames, looking at each.
fn watch(rt: &mut Runtime<State>, change: impl FnOnce(&mut State), n: usize, mut each: impl FnMut(&Runtime<State>)) {
    rt.update(|s, tx| {
        change(s);
        tx.animated();
    });
    for _ in 0..n {
        rt.frame(FRAME);
        each(rt);
    }
}

#[test]
fn closing_a_tab_moves_the_rows_under_it_one_after_the_other_and_nothing_fades() {
    let Rows { mut rt, loose, .. } = rows(false);
    let [a, b, c, d] = loose[..] else { unreachable!() };
    let (above, from) = (y(&rt, a), [y(&rt, c), y(&rt, d)]);
    let (mut led, mut cut) = (false, false);
    watch(&mut rt, |s| s.close(b), 40, |rt| {
        let gone = [from[0] - y(rt, c), from[1] - y(rt, d)];
        assert!(gone[0] >= gone[1] - 0.01, "the nearer row is never behind: {gone:?}");
        led |= gone[0] > gone[1] + 1.0;
        assert_eq!(y(rt, a), above, "a row above stays put");
        if let Some(e) = leaving(rt, &format!("tab-cell-{}", b.0)).filter(|e| e.rect[3] > 1.0) {
            cut |= e.rect[3] < 30.0;
            assert!(e.opacity > 0.99, "the closed row is cut, not faded: {}", e.opacity);
        }
    });
    assert!(led, "the nearer row sets off first");
    assert!(cut, "the closed row's place closes over it");
    assert_eq!([y(&rt, c), y(&rt, d)], [from[0] - 36.0, from[1] - 36.0]);
}

#[test]
fn folding_a_folder_closes_over_its_rows_without_a_fade() {
    let Rows { mut rt, loose, folder } = rows(false);
    let key = format!("folder-children-{}", folder.0);
    let from = y(&rt, loose[0]);
    let mut seen = 0;
    watch(&mut rt, |s| s.toggle_folder(folder), 40, |rt| {
        if let Some(e) = leaving(rt, &key).filter(|e| e.rect[3] > 1.0) {
            seen += 1;
            assert!(e.opacity > 0.99, "a folder's rows are cut, not faded: {}", e.opacity);
            assert!(e.rect[1] + e.rect[3] <= y(rt, loose[0]) + 0.5, "never over the rows under them");
        }
    });
    assert!(seen > 3, "the fold is seen");
    assert_eq!(y(&rt, loose[0]), from - 72.0);
}

#[test]
fn a_link_opened_behind_slides_in_from_the_page() {
    let Rows { mut rt, loose, .. } = rows(false);
    let mut xs = vec![];
    watch(
        &mut rt,
        |s| {
            let e = Event::OpenTab { from: loose[0].0, url: "https://behind.example/".into(), foreground: false, private: false };
            s.on_engine(e, &mut rune::Tx::default());
        },
        40,
        |rt| {
            let cell = rt.elements().into_iter().find(|e| e.text.as_deref().is_some_and(|t| t.contains("behind")));
            xs.extend(cell.map(|e| (e.rect[0], e.opacity)));
        },
    );
    let rest = xs.last().expect("the new row is drawn").0;
    assert!(xs[0].0 > rest + 60.0, "it starts on the page's side: {xs:?}");
    assert!(xs.windows(2).all(|w| w[1].0 <= w[0].0 + 0.01), "and never turns back: {xs:?}");
    assert!(xs.iter().all(|x| x.1 > 0.99), "whole all the way: {xs:?}");
}

#[test]
fn a_tab_moved_to_a_folder_travels_there_and_a_dropped_one_is_already_there() {
    let Rows { mut rt, loose, folder } = rows(false);
    let d = loose[3];
    let from = y(&rt, d);
    let mut ys = vec![];
    watch(&mut rt, |s| s.place_tab_in_folder(d, folder), 40, |rt| ys.push(y(rt, d)));
    let to = *ys.last().unwrap();
    assert!(to < from - 60.0, "the folder is above");
    assert!((ys[0] - from).abs() < 20.0, "it sets off from its old place: {from} {ys:?}");
    assert!(ys.windows(2).all(|w| w[1] <= w[0] + 0.01), "straight there: {ys:?}");

    // Under the hand, it is where it was let go from the first frame.
    let Rows { mut rt, loose, folder } = rows(false);
    let d = loose[3];
    rt.update(|s, _| {
        s.drag = Some(lointain::drag::Drag { item: lointain::drag::DragItem::Tab(d), tab: d, over: None, last: None, at: Some([100.0, 300.0]), grab: [0.0, 0.0] });
    });
    rt.frame(FRAME);
    let mut ys = vec![];
    watch(
        &mut rt,
        |s| {
            s.drop_tab(d, lointain::drag::Spot::FolderTab { folder, gap: 2, on_header: true });
            s.drag = None;
        },
        40,
        |rt| ys.push(y(rt, d)),
    );
    assert!((ys[0] - ys[39]).abs() < 1.0, "a dropped row does not travel again: {ys:?}");
}

#[test]
fn a_space_switch_is_whole_at_once() {
    let Rows { mut rt, folder, .. } = rows(false);
    let next = rt.state.b.spaces.iter().map(|s| s.id).find(|&i| i != rt.state.b.active_space).expect("two spaces");
    watch(&mut rt, |s| { let _ = s.b.switch_space(next); }, 10, |rt| {
        let ghosts: Vec<_> = rt.elements().into_iter().filter(|e| e.exiting && e.opacity > 0.0 && e.key.as_deref().is_some_and(|k| k.starts_with("tab-cell-"))).collect();
        assert!(ghosts.is_empty(), "rows of the old Space over the new one: {:?}", ghosts.len());
    });
    let back = rt.state.b.spaces.iter().find(|s| s.folder(folder).is_some()).unwrap().id;
    // Every element of the list, where it is and how solid (a sleeping tab's icon rests dim).
    let list = |rt: &Runtime<State>| -> Vec<_> {
        let els = rt.elements().into_iter().filter(|e| !e.exiting && e.path.contains("sidebar-scroll/"));
        els.map(|e| (e.path, e.rect.map(f32::round), (e.opacity * 100.0).round())).collect()
    };
    let mut seen = vec![];
    watch(&mut rt, |s| { let _ = s.b.switch_space(back); }, 40, |rt| seen.push(list(rt)));
    let late: Vec<_> = seen[0].iter().filter(|e| !seen[39].contains(e)).collect();
    assert!(!seen[0].is_empty() && late.is_empty(), "still arriving after the first frame: {late:?}");
}

#[test]
fn under_reduce_motion_rows_are_just_there() {
    let Rows { mut rt, loose, .. } = rows(true);
    let from = y(&rt, loose[2]);
    let mut ys = vec![];
    watch(&mut rt, |s| s.close(loose[1]), 3, |rt| {
        ys.push(y(rt, loose[2]));
        assert!(leaving(rt, &format!("tab-cell-{}", loose[1].0)).is_none_or(|e| e.opacity == 0.0), "no fade in its place");
    });
    assert_eq!(ys[0], from - 36.0);
}

#[test]
fn a_folder_kept_from_its_menu_travels_there_whole_and_answers_a_click_on_the_way() {
    let Rows { mut rt, folder, .. } = rows(false);
    let key = format!("folder-{}", folder.0);
    let from = rect_of(&rt, &key).unwrap()[1];
    let mut ys = vec![];
    watch(&mut rt, |s| s.convert_folder(folder, Section::Kept), 1, |_| ());
    for _ in 0..24 {
        let e = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(&key) && !e.exiting).expect("drawn");
        assert!(e.opacity > 0.99, "it does not fade in: {}", e.opacity);
        ys.push(e.rect[1]);
        rt.pointer_move(e.rect[0] + 60.0, e.rect[1] + 17.0);
        rt.frame(FRAME);
        assert_eq!(rt.state.hovered_folder, Some(folder), "the pointer reaches it at {ys:?}");
    }
    assert!((ys[0] - from).abs() < 20.0 && ys[23] < from - 30.0, "{from} {ys:?}");
}

#[test]
fn a_folder_pushed_down_never_runs_into_the_one_under_it() {
    let Rows { mut rt, loose, folder } = rows(false);
    let sp = rt.state.b.active_space;
    let under = rt.state.b.create_folder(sp, "Under", Section::Regular, &[loose[3]]).unwrap();
    for _ in 0..60 {
        rt.update(|_, tx| tx.animated());
        rt.frame(FRAME);
    }
    let last = rt.state.b.current().folder(folder).unwrap().tabs[1];
    watch(&mut rt, |s| s.keep_tab(loose[1]), 40, |rt| {
        let gap = rect_of(rt, &format!("folder-{}", under.0)).unwrap()[1] - y(rt, last);
        assert!(gap > 24.0, "the titles touch: {gap}");
    });
}

/// Judge's round 1, F2: a double-click on a folder folds it and opens it again on the way.
#[test]
fn a_folder_opened_again_before_it_has_closed_never_shows_past_its_lower_edge() {
    let Rows { mut rt, folder, .. } = rows(false);
    let last = rt.state.b.current().folder(folder).unwrap().tabs[1];
    watch(&mut rt, |s| s.toggle_folder(folder), 10, |_| ());
    rt.update(|s, tx| {
        s.toggle_folder(folder);
        tx.animated();
    });
    let mut past = 0;
    for _ in 0..12 {
        rt.frame(FRAME);
        let (b, r) = (rect_of(&rt, &format!("folder-children-{}", folder.0)).unwrap(), rect_of(&rt, &tab(last)).unwrap());
        let at = r[1] + r[3] / 2.0;
        if at > b[1] + b[3] + 4.0 {
            past += 1;
            rt.pointer_move(r[0] + 60.0, at);
            rt.frame(0.0);
            assert_ne!(rt.state.hovered, Some(last), "it is cut there: {r:?} in {b:?}");
        }
    }
    assert!(past > 1, "caught on the way");
}

/// Judge's round 1, F5: the row still closing belongs to the Space it was in.
#[test]
fn a_row_still_closing_does_not_follow_into_the_next_space() {
    let Rows { mut rt, loose, .. } = rows(false);
    let next = rt.state.b.spaces.iter().map(|s| s.id).find(|&i| i != rt.state.b.active_space).unwrap();
    let cell = format!("tab-cell-{}", loose[1].0);
    watch(&mut rt, |s| s.close(loose[1]), 3, |_| ());
    assert!(leaving(&rt, &cell).is_some(), "it is on its way out");
    watch(&mut rt, |s| _ = s.b.switch_space(next), 6, |rt| {
        assert!(leaving(rt, &cell).is_none_or(|e| e.opacity == 0.0), "in the other Space's list");
    });
}

/// The delays of one change are not played again by the next thing that moves the rows (F8).
#[test]
fn once_the_rows_are_in_place_the_change_is_forgotten() {
    let Rows { mut rt, loose, .. } = rows(false);
    watch(&mut rt, |s| s.close(loose[0]), 40, |_| ());
    let from = [y(&rt, loose[1]), y(&rt, loose[3])];
    let sp = rt.state.b.active_space;
    watch(&mut rt, |s| _ = s.b.rename_space(sp, "Another name"), 1, |_| ());
    assert_eq!([y(&rt, loose[1]), y(&rt, loose[3])], from);
    assert!(!rt.state.row_motion.borrow_mut().poll(1e9, &mut rune::Tx::default()), "nothing is left to forget");
}
