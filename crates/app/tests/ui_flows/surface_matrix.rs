//! What opening one surface does to another that is open: every ordered pair of the 14, by a direct
//! call and by every key, click and page event that opens the second. `surfaces.rs` has the rules;
//! `surface_lifecycle.rs` has what closing one cleans up, Escape and where the keys go.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use crate::common::*;
use lointain::nav_history::{self, NavDirection};
use lointain::sidebar_keys;
use lointain::state::{BarMode, State};
use lointain_core::Section;
use lointain_core::commands::Action;
use lointain_core::keys::Keymap;
use lointain_engine::Event;
use lointain_engine::seam::{Command, Host, Replay};
use rune::{Key, KeyEvent, Mods, Tx};

/// Row: what is open. Column: what is opened over it.
///
/// - `ok` the first closes and the second opens, by a key or a click in the window too (or by the
///   page's event, for one that only the page opens).
/// - `ok!` the same, but only by an event from Chromium: every key and click is stopped.
/// - `ok-` the same by a direct call: every key, click and event lands on the first, or is refused.
/// - `ok*` the direct call is refused, and a key in the window replaces it.
/// - `ref` the second does not open.
/// - `int` both stay: the sidebar's keys wait, or a link preview stays beside the zoom.
///
/// No cell may say `both`: two that were never meant to be up together.
const SURFACE_GRID: &str = "\
                 bar find conf swit tab_ page site zoom nav_ link side rena crea fold
bar                .   ok  ok!  ok-  ok-  ok-  ok-  ref  ref  ok-   ok  ok-  ok-  ok-
find              ok    .  ok!  ok-  ok-  ok-  ok-  ref  ref  ok-   ok  ok-  ok-  ok-
confirm          ok-  ok-    .  ok-  ok-  ok-  ref  ref  ref  ref  ref  ref  ref  ref
switcher         ok-  ok-  ok!    .  ok-  ok-  ok-  ok-  ok-  ok-  ok-  ok-  ok-  ok-
tab_menu         ok-  ok-  ok!  ok-    .  ok-  ok-  ok-  ok-  ok-  ok-  ok-  ok-  ok-
page_menu        ok-  ok-  ok!  ok-  ok-    .  ok-  ok-  ok-  ok-  ok-  ok-  ok-  ok-
site_info         ok   ok   ok   ok  ok-   ok    .   ok   ok   ok   ok   ok   ok   ok
zoom_popover      ok   ok   ok   ok   ok   ok   ok    .   ok   ok   ok   ok   ok   ok
nav_history       ok   ok   ok   ok   ok   ok   ok   ok    .   ok   ok   ok   ok   ok
link_preview      ok   ok   ok   ok   ok   ok   ok  int  ref    .   ok   ok   ok   ok
sidebar_keys      ok   ok   ok  int  int  int  int  int  int   ok    .   ok  ok-   ok
renaming         ok!  ok!  ok!  ok!   ok   ok   ok   ok  ok*   ok  ok!    .   ok   ok
creating_space   ok!  ok!  ok!  ok!   ok   ok   ok   ok  ref   ok  ok!  ok!    .   ok
folder_editor    ok!  ok!  ok!  ok!   ok   ok   ok   ok  ref   ok  ok!   ok   ok    .
";

// ---- The surfaces, and how each is opened ------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Surface {
    Bar,
    Find,
    Confirm,
    Switcher,
    TabMenu,
    PageMenu,
    SiteInfo,
    ZoomPopover,
    NavHistory,
    LinkPreview,
    SidebarKeys,
    Renaming,
    CreatingSpace,
    FolderEditor,
}

/// Four-way result after firing one real window or Chromium route for `b` while `a` is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RealCell {
    /// `!a && b`: closed `a` and opened `b`.
    Replaced,
    /// `!a && !b`: e.g. clicking the sidebar through a modal backdrop dismissed `a` without opening `b`.
    DismissedOnly,
    /// `a && !b`: guard or key handler kept `a` open and ignored `b`.
    Blocked,
    /// `a && b`: both surfaces stayed open at once.
    Overlapped,
}

impl Surface {
    const ALL: [Surface; 14] = [
        Surface::Bar,
        Surface::Find,
        Surface::Confirm,
        Surface::Switcher,
        Surface::TabMenu,
        Surface::PageMenu,
        Surface::SiteInfo,
        Surface::ZoomPopover,
        Surface::NavHistory,
        Surface::LinkPreview,
        Surface::SidebarKeys,
        Surface::Renaming,
        Surface::CreatingSpace,
        Surface::FolderEditor,
    ];

    /// Surfaces that live in `bar_window` in production (whose keys go to `lointain::bar::on_key`).
    fn in_bar_window(self) -> bool {
        matches!(
            self,
            Surface::Bar | Surface::Find | Surface::Confirm | Surface::Switcher | Surface::TabMenu | Surface::PageMenu
        )
    }

    fn is_active(self, s: &State) -> bool {
        match self {
            Surface::Bar => s.bar.open && s.bar.mode != BarMode::Find,
            Surface::Find => s.bar.open && s.bar.mode == BarMode::Find,
            Surface::Confirm => s.confirm.is_some(),
            Surface::Switcher => s.switcher.is_active(),
            Surface::TabMenu => s.tab_menu.is_some(),
            Surface::PageMenu => s.page_menu.is_some(),
            Surface::SiteInfo => s.site_info.is_some(),
            Surface::ZoomPopover => s.zoom_popover.is_some(),
            Surface::NavHistory => s.nav_history.is_open(),
            Surface::LinkPreview => s.link_preview.is_some(),
            Surface::SidebarKeys => s.sidebar_keys.is_on(),
            Surface::Renaming => s.renaming.is_some(),
            Surface::CreatingSpace => s.creating_space.is_some(),
            Surface::FolderEditor => s.folder_editor.is_some(),
        }
    }

    fn open_direct(self, rt: &mut rune::Runtime<State>, req: u64) {
        let active_tab = rt.state.b.current().active.unwrap();
        let active_space = rt.state.b.active_space;
        let mut tx = Tx::default();
        match self {
            Surface::Bar => rt.state.open_bar(BarMode::NewTab, &mut tx),
            Surface::Find => {
                lointain::find::open(&mut rt.state, &mut tx);
                rt.state.bar.query = rune::TextEdit::new("needle");
            }
            Surface::Confirm => {
                assert!(rt.state.open_archive_space_popup(active_space, None, &mut tx));
            }
            Surface::Switcher => {
                lointain::switcher::step(&mut rt.state, false, &mut tx);
                rt.frame(0.0);
                rt.frame(0.25);
                return;
            }
            Surface::TabMenu => {
                rt.state.press_space_name("space-name", Some([10.0, 88.0, 200.0, 28.0]), &mut tx);
            }
            Surface::PageMenu => {
                assert!(rt.state.open_page_menu(page_menu_at(req, active_tab.0), &mut tx));
            }
            Surface::SiteInfo => rt.state.toggle_site_info(&mut tx),
            Surface::ZoomPopover => rt.state.open_zoom_popover(active_tab, false, &mut tx),
            Surface::NavHistory => {
                rt.state.pages.set_nav(active_tab, lointain::state::Nav { back: true, ..rt.state.pages.nav(active_tab).unwrap_or_default() });
                nav_history::open(&mut rt.state, NavDirection::Back, [162.0, 5.0, 28.0, 28.0], false, false, &mut tx);
                if let Some(open_req) = rt.state.nav_history.open.as_ref().map(|m| m.req) {
                    rt.state.on_nav_history_event(active_tab.into(), open_req, 1, nav_entries());
                }
            }
            Surface::LinkPreview => {
                rt.state.open_link_preview(Some(active_tab), "https://example.org/preview", false, &mut tx);
            }
            Surface::SidebarKeys => sidebar_keys::toggle(&mut rt.state, &mut tx),
            Surface::Renaming => rt.state.start_space_rename(active_space, &mut tx),
            Surface::CreatingSpace => {
                rt.state.start_new_space(&mut tx);
                if let Some(edit) = &mut rt.state.creating_space {
                    *edit = rune::TextEdit::new("Draft");
                }
            }
            Surface::FolderEditor => {
                rt.state.start_folder_editor(None, Section::Regular, vec![], &mut tx);
                if let Some(ed) = &mut rt.state.folder_editor {
                    ed.input = rune::TextEdit::new("DraftFolder");
                }
            }
        }
        rt.frame(1.0 / 60.0);
    }
}

/// What `SURFACE_GRID` says of opening `b` over `a`.
fn expected(a: Surface, b: Surface) -> &'static str {
    let named = |word: &str, s: Surface| format!("{s:?}").to_lowercase().starts_with(&word.replace('_', ""));
    let mut lines = SURFACE_GRID.lines();
    let column = lines.next().and_then(|l| l.split_whitespace().nth(b as usize)).expect("a name for each column");
    let mut row = lines.nth(a as usize).expect("a row for each surface").split_whitespace();
    assert!(named(row.next().expect("the row's name"), a) && named(column, b), "the grid is not in the order of `Surface`");
    row.nth(b as usize).expect("a cell for each surface")
}

// ---- Real-UI test harness (with bare-window control) --------------------------------------------

struct RealUiRects {
    site: [f32; 4],
    zoom: [f32; 4],
    back: [f32; 4],
    space: [f32; 4],
    new_space: [f32; 4],
    folder: [f32; 4],
    tab: [f32; 4],
    folder_key: String,
    tab_key: String,
}

fn keymap_with_bindable_actions() -> Keymap {
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();
    Keymap::parse("\"folder.new_regular\" = \"f6\"\n\"space.rename\" = \"f7\"\n", &actions)
        .expect("valid test keys.toml bindings for folder.new_regular (F6) and space.rename (F7)")
}

fn setup_real_ui() -> (rune::Runtime<State>, Rc<RefCell<Replay>>, RealUiRects) {
    let (engine, replay) = Replay::shared(vec![]);
    let mut s = State::demo();
    s.bar_inline = true;
    s.engine = engine;
    s.engine_live = true;
    s.set_keymap(keymap_with_bindable_actions());
    let sp = s.b.active_space;
    let fid = s.b.create_folder(sp, "Work", Section::Regular, &[]).unwrap();
    let active = s.b.current().active.unwrap();
    let all_tabs: Vec<_> = s.b.current().ordered().collect();
    for t in all_tabs {
        s.pages.attach_live(t, s.b.tab_jar(t));
        if let Some(tab) = s.b.tab_mut(t) {
            tab.loading = false;
        }
        s.pages.set_secure(t, true);
        s.pages.set_nav(t, lointain::state::Nav { back: true, ..s.pages.nav(t).unwrap_or_default() });
    }
    s.seed_zoom(125, true, true, false);
    let rt = runtime_for(s, STANDARD);
    let folder_key = format!("folder-{}", fid.0);
    let tab_key = format!("tab-{}", active.0);
    let rects = RealUiRects {
        site: rect_of(&rt, "site-info-button").expect("site-info-button"),
        zoom: rect_of(&rt, "zoom-badge").expect("zoom-badge"),
        back: rect_of(&rt, "nav-back").expect("nav-back"),
        space: rect_of(&rt, "space-name").expect("space-name"),
        new_space: rect_of(&rt, "new-space-button").expect("new-space-button"),
        folder: rect_of(&rt, &folder_key).expect("folder"),
        tab: rect_of(&rt, &tab_key).expect("active tab"),
        folder_key,
        tab_key,
    };
    (rt, replay, rects)
}

fn click_rect(rt: &mut rune::Runtime<State>, r: [f32; 4]) {
    click_point(rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
}

fn dbl_click_rect(rt: &mut rune::Runtime<State>, r: [f32; 4]) {
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    a_while_later(rt);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn right_click_rect(rt: &mut rune::Runtime<State>, r: [f32; 4]) {
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

/// Sends a window key through `lointain::bar::on_key` when the active surface lives in `bar_window`
/// in production, and through the main window (`crate::on_key`) otherwise.
fn send_win_key(rt: &mut rune::Runtime<State>, key: Key, mods: Mods, in_bar_window: bool) {
    if in_bar_window {
        let ev = KeyEvent { key, mods };
        rt.update(|s, tx| {
            let _ = lointain::bar::on_key(s, &ev, tx);
        });
        rt.frame(1.0 / 60.0);
    } else {
        send_key(rt, key, mods);
    }
}

fn open_via_real_ui(rt: &mut rune::Runtime<State>, replay: &Rc<RefCell<Replay>>, rects: &RealUiRects, a: Surface) {
    let active = rt.state.b.current().active.unwrap();
    match a {
        Surface::Bar => send_key(rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() }),
        Surface::Find => {
            send_key(rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() });
            type_text(rt, "abc");
        }
        // `space.let_go` is bound to `⇧⌘W` by default (`crates/core/src/keys.rs:419`).
        Surface::Confirm => send_key(rt, Key::Command('w'), Mods { cmd: true, shift: true, ..Mods::default() }),
        Surface::Switcher => {
            replay.borrow_mut().deliver(Event::SwitcherStep { reverse: false });
            rt.frame(0.0);
            rt.frame(0.25);
        }
        Surface::TabMenu => right_click_rect(rt, rects.tab),
        Surface::PageMenu => {
            replay.borrow_mut().deliver(Event::PageContextMenu(page_menu_at(1, active.0)));
            rt.frame(1.0 / 60.0);
        }
        Surface::SiteInfo => click_rect(rt, rects.site),
        Surface::ZoomPopover => click_rect(rt, rects.zoom),
        Surface::NavHistory => {
            rt.pointer_move(rects.back[0] + rects.back[2] * 0.5, rects.back[1] + rects.back[3] * 0.5);
            rt.frame(1.0 / 60.0);
            rt.frame(0.40);
            let req = rt.state.nav_history.open.as_ref().expect("nav_history must arm from clean window").req;
            replay.borrow_mut().deliver(Event::NavHistory { tab: active.into(), req, current_index: 1, entries: nav_entries() });
            rt.frame(1.0 / 60.0);
        }
        Surface::LinkPreview => {
            replay.borrow_mut().deliver(Event::LinkPreview { from: active.into(), url: "https://example.org/p".into(), private: false });
            rt.frame(1.0 / 60.0);
        }
        Surface::SidebarKeys => send_key(rt, Key::Command('s'), Mods { cmd: true, alt: true, ..Mods::default() }),
        Surface::Renaming => dbl_click_rect(rt, rects.space),
        Surface::CreatingSpace => click_rect(rt, rects.new_space),
        Surface::FolderEditor => dbl_click_rect(rt, rects.folder),
    }
}

/// Every real window-input, bindable-shortcut, and Chromium-event route for opening `b`.
/// Every route listed here is first verified on a bare window by
/// `every_real_ui_route_opens_its_target_from_clean_window`.
fn real_routes_for(b: Surface) -> &'static [&'static str] {
    match b {
        Surface::Bar => &["win:Cmd+T", "cef:Shortcut(bar.open)"],
        Surface::Find => &["win:Cmd+F", "cef:Shortcut(find.open)"],
        Surface::Confirm => &["win:Shift+Cmd+W", "cef:Shortcut(space.let_go)", "state+cef:MoveBusy"],
        Surface::Switcher => &["win:Ctrl+Tab", "cef:SwitcherStep"],
        Surface::TabMenu => &["win:RightClickTab", "win:ClickSpaceName"],
        Surface::PageMenu => &["cef:PageContextMenu"],
        Surface::SiteInfo => &["win:ClickSiteInfo"],
        Surface::ZoomPopover => &["win:Cmd+=", "win:ClickZoomBadge", "cef:Shortcut(page.zoom_in)", "cef:ZoomMenu"],
        Surface::NavHistory => &["win:HoverBack350ms", "win:FocusBack+ArrowDown"],
        Surface::LinkPreview => &["cef:LinkPreview"],
        Surface::SidebarKeys => &["win:Opt+Cmd+S", "cef:Shortcut(sidebar.focus)"],
        Surface::Renaming => &["win:DblClickSpaceName", "win:BoundKey(space.rename)", "cef:Shortcut(space.rename)"],
        Surface::CreatingSpace => &["win:ClickNewSpace"],
        Surface::FolderEditor => &["win:DblClickFolder", "win:BoundKey(folder.new_regular)", "cef:Shortcut(folder.new_regular)"],
    }
}

fn fire_route(
    rt: &mut rune::Runtime<State>,
    replay: &Rc<RefCell<Replay>>,
    rects: &RealUiRects,
    route: &str,
    in_bar_window: bool,
    held_ctrl: bool,
) {
    let active = rt.state.b.current().active.unwrap();
    let sp2 = rt.state.b.spaces[1].id;
    let m = |base: Mods| Mods { ctrl: base.ctrl || held_ctrl, ..base };
    match route {
        "win:Cmd+T" => send_win_key(rt, Key::Command('t'), m(Mods { cmd: true, ..Mods::default() }), in_bar_window),
        "cef:Shortcut(bar.open)" => {
            replay.borrow_mut().deliver(Event::Shortcut("bar.open".into()));
            rt.frame(1.0 / 60.0);
        }
        "win:Cmd+F" => send_win_key(rt, Key::Command('f'), m(Mods { cmd: true, ..Mods::default() }), in_bar_window),
        "cef:Shortcut(find.open)" => {
            replay.borrow_mut().deliver(Event::Shortcut("find.open".into()));
            rt.frame(1.0 / 60.0);
        }
        "win:Shift+Cmd+W" => send_win_key(rt, Key::Command('w'), m(Mods { cmd: true, shift: true, ..Mods::default() }), in_bar_window),
        "cef:Shortcut(space.let_go)" => {
            replay.borrow_mut().deliver(Event::Shortcut("space.let_go".into()));
            rt.frame(1.0 / 60.0);
        }
        "state+cef:MoveBusy" => {
            // Seed a cross-jar move so Chromium's `Event::Busy { busy: true }` opens `MoveBusy` confirm.
            rt.state.move_tab_to_space_by_id(active, sp2);
            let req = rt.state.pending_move.as_ref().expect("cross-jar move arms pending_move").req;
            replay.borrow_mut().deliver(Event::Busy { tab: active.into(), req, busy: true });
            rt.frame(1.0 / 60.0);
        }
        "win:Ctrl+Tab" => {
            send_win_key(rt, Key::Tab, m(Mods { ctrl: true, ..Mods::default() }), in_bar_window);
            rt.frame(0.25);
        }
        "cef:SwitcherStep" => {
            replay.borrow_mut().deliver(Event::SwitcherStep { reverse: false });
            rt.frame(0.0);
            rt.frame(0.25);
        }
        "win:RightClickTab" => right_click_rect(rt, rects.tab),
        "win:ClickSpaceName" => click_rect(rt, rects.space),
        "cef:PageContextMenu" => {
            replay.borrow_mut().deliver(Event::PageContextMenu(page_menu_at(2, active.0)));
            rt.frame(1.0 / 60.0);
        }
        "win:ClickSiteInfo" => click_rect(rt, rects.site),
        "win:Cmd+=" => send_win_key(rt, Key::Command('='), m(Mods { cmd: true, ..Mods::default() }), in_bar_window),
        "win:ClickZoomBadge" => click_rect(rt, rects.zoom),
        "cef:Shortcut(page.zoom_in)" => {
            replay.borrow_mut().deliver(Event::Shortcut("page.zoom_in".into()));
            rt.frame(1.0 / 60.0);
        }
        "cef:ZoomMenu" => {
            replay.borrow_mut().deliver(Event::ZoomMenu { tab: active.into() });
            rt.frame(1.0 / 60.0);
        }
        "win:HoverBack350ms" => {
            rt.pointer_move(rects.back[0] + rects.back[2] * 0.5, rects.back[1] + rects.back[3] * 0.5);
            rt.frame(1.0 / 60.0);
            rt.frame(0.40);
            if let Some(req) = rt.state.nav_history.open.as_ref().map(|m| m.req) {
                replay.borrow_mut().deliver(Event::NavHistory { tab: active.into(), req, current_index: 1, entries: nav_entries() });
                rt.frame(1.0 / 60.0);
            }
        }
        "win:FocusBack+ArrowDown" => {
            rt.update(|_, tx| tx.focus("nav-back", true));
            rt.frame(1.0 / 60.0);
            send_win_key(rt, Key::Down, m(Mods::default()), in_bar_window);
            if let Some(req) = rt.state.nav_history.open.as_ref().map(|m| m.req) {
                replay.borrow_mut().deliver(Event::NavHistory { tab: active.into(), req, current_index: 1, entries: nav_entries() });
                rt.frame(1.0 / 60.0);
            }
        }
        "cef:LinkPreview" => {
            replay.borrow_mut().deliver(Event::LinkPreview { from: active.into(), url: "https://example.org/p2".into(), private: false });
            rt.frame(1.0 / 60.0);
        }
        "win:Opt+Cmd+S" => send_win_key(rt, Key::Command('s'), m(Mods { cmd: true, alt: true, ..Mods::default() }), in_bar_window),
        "cef:Shortcut(sidebar.focus)" => {
            replay.borrow_mut().deliver(Event::Shortcut("sidebar.focus".into()));
            rt.frame(1.0 / 60.0);
        }
        "win:DblClickSpaceName" => dbl_click_rect(rt, rects.space),
        "win:BoundKey(space.rename)" => send_win_key(rt, Key::Function(7), m(Mods::default()), in_bar_window),
        "cef:Shortcut(space.rename)" => {
            replay.borrow_mut().deliver(Event::Shortcut("space.rename".into()));
            rt.frame(1.0 / 60.0);
        }
        "win:ClickNewSpace" => click_rect(rt, rects.new_space),
        "win:DblClickFolder" => dbl_click_rect(rt, rects.folder),
        "win:BoundKey(folder.new_regular)" => send_win_key(rt, Key::Function(6), m(Mods::default()), in_bar_window),
        "cef:Shortcut(folder.new_regular)" => {
            replay.borrow_mut().deliver(Event::Shortcut("folder.new_regular".into()));
            rt.frame(1.0 / 60.0);
        }
        other => unreachable!("unknown route {other}"),
    }
}

// ---- Bare-window control: EVERY real route MUST open its target on a clean window ---------------

#[test]
fn every_real_ui_route_opens_its_target_from_clean_window() {
    for &b in &Surface::ALL {
        let routes = real_routes_for(b);
        assert!(!routes.is_empty(), "{b:?} must declare at least one real trigger route");
        for &route in routes {
            let (mut rt, replay, rects) = setup_real_ui();
            fire_route(&mut rt, &replay, &rects, route, false, false);
            assert!(
                b.is_active(&rt.state),
                "bare-window check failed: route {route:?} did NOT open {b:?}"
            );
            assert_state_invariants(&rt.state, &format!("bare-window {b:?} via {route}"));
        }
    }
}

// ---- Pending-only phases vs visible overlays ----------------------------------------------------

#[test]
fn pending_only_states_interaction_with_visible_overlays() {
    // Checks every pending-not-visible state (`nav_history.pending_open`, `switcher` Armed before
    // 140ms reveal, `copy_hint` Pending before 650ms, `hover_preview` Pending before dwell,
    // `site_info_req` in flight, `pending_move`) when a visible modal (`bar`) opens over it.
    let (mut rt, replay, rects) = setup_real_ui();
    let active = rt.state.b.current().active.unwrap();
    let other_tab = rt.state.b.current().ordered().find(|&t| t != active).unwrap();
    let sp2 = rt.state.b.spaces[1].id;

    // 1. `nav_history.pending_open` (hover < 350ms, NOT open yet) -> opening Bar suppresses it.
    rt.pointer_move(rects.back[0] + rects.back[2] * 0.5, rects.back[1] + rects.back[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.nav_history.pending_open.is_some() && !rt.state.nav_history.is_open());
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    rt.frame(0.40);
    assert!(rt.state.bar.open && !rt.state.nav_history.is_open());
    press(&mut rt, Key::Escape);

    // 2. `switcher` Armed (before 140ms reveal, `is_active && !is_visible`) -> `bar` cancels it cleanly.
    replay.borrow_mut().deliver(Event::SwitcherStep { reverse: false });
    rt.frame(0.05);
    assert!(rt.state.switcher.is_active() && !rt.state.switcher.is_visible());
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open && !rt.state.switcher.is_active());
    press(&mut rt, Key::Escape);

    // 3. `copy_hint` Pending (before 650ms) -> suppressed once `bar` opens (cleared before reveal).
    rt.update(|s, tx| lointain::copy_hint::on_hover(s, true, tx));
    assert!(rt.state.copy_hint.is_pending() && !rt.state.copy_hint.is_visible());
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open && !rt.state.copy_hint.is_active());
    press(&mut rt, Key::Escape);

    // 4. `hover_preview` Pending -> suppressed once `bar` opens (cleared synchronously by `open_bar`).
    rt.update(|s, tx| lointain::hover_preview::on_enter(s, other_tab, tx));
    assert!(rt.state.hover_preview.is_pending() && !rt.state.hover_preview.is_visible());
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    assert!(rt.state.bar.open && !rt.state.hover_preview.is_active(), "open_bar clears pending hover_preview immediately");
    press(&mut rt, Key::Escape);

    // 5. `site_info_req` (opened, waiting for Chromium permissions) -> `bar` closes it and stale
    //    `Event::SitePermissions` for that `req` is ignored.
    click_rect(&mut rt, rects.site);
    let stale_req = rt.state.site_info_req;
    let origin = rt.state.site_info.as_ref().expect("site_info open").origin.clone();
    assert!(rt.state.site_info.as_ref().is_some_and(|i| i.permissions.is_none()));
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.site_info.is_none());
    replay.borrow_mut().deliver(Event::SitePermissions {
        tab: active.into(),
        origin,
        req: stale_req,
        permissions: None,
        error: None,
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.site_info.is_none() && rt.state.bar.open);
    press(&mut rt, Key::Escape);

    // 6. `pending_move` (waiting on `AskBusy`) -> opening `bar` does NOT open `MoveBusy` until `Event::Busy`;
    //    if `Event::Busy { busy: true }` arrives, `MoveBusy` confirmation replaces `bar` cleanly.
    rt.state.move_tab_to_space_by_id(active, sp2);
    let move_req = rt.state.pending_move.as_ref().expect("pending_move armed").req;
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open && rt.state.confirm.is_none());
    replay.borrow_mut().deliver(Event::Busy { tab: active.into(), req: move_req, busy: true });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm.is_some() && !rt.state.bar.open);
}

// ---- The grid, row by row -----------------------------------------------------------------------

fn verify_row(a: Surface) {
    let in_bar_window = a.in_bar_window();
    let held_ctrl = a == Surface::Switcher;
    let covers_page = in_bar_window;
    let mut mismatches: Vec<String> = Vec::new();

    for &b in &Surface::ALL {
        if a == b {
            continue;
        }
        let label = format!("{a:?} -> {b:?}");

        // 1. Direct API transition + mandatory Chromium / Host cleanup.
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let active_tab = rt.state.b.current().active.unwrap();
        a.open_direct(&mut rt, 1);
        assert!(a.is_active(&rt.state), "direct setup: {a:?} must open");
        let preview_key = rt.state.link_preview.as_ref().map(|p| p.key);
        b.open_direct(&mut rt, 2);
        let (direct_a, direct_b) = (a.is_active(&rt.state), b.is_active(&rt.state));
        assert_state_invariants(&rt.state, &format!("direct {label}"));

        if !direct_a {
            let r = replay.borrow();
            match a {
                Surface::PageMenu => assert!(
                    r.sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 1 })),
                    "{label}: replacing page_menu must send PageMenuCancel {{ req: 1 }}"
                ),
                Surface::Find => assert!(
                    r.sent.iter().any(|c| matches!(c, Command::StopFinding(t) if *t == active_tab.into())),
                    "{label}: replacing find must send StopFinding"
                ),
                Surface::LinkPreview => {
                    let key = preview_key.expect("link_preview key");
                    assert!(
                        r.sent.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == key)),
                        "{label}: replacing link_preview must close ephemeral page {key}"
                    );
                }
                Surface::ZoomPopover => assert_eq!(
                    r.host.iter().rev().find_map(|h| match h { Host::ZoomPopoverOpen(v) => Some(*v), _ => None }),
                    Some(false),
                    "{label}: dismissing zoom_popover must sync Host::ZoomPopoverOpen(false)"
                ),
                Surface::NavHistory => assert_eq!(
                    r.host.iter().rev().find_map(|h| match h { Host::NavHistoryOpen(v) => Some(*v), _ => None }),
                    Some(false),
                    "{label}: dismissing nav_history must sync Host::NavHistoryOpen(false)"
                ),
                Surface::Switcher => assert_eq!(
                    r.host.iter().rev().find_map(|h| match h { Host::SwitcherActive(v) => Some(*v), _ => None }),
                    Some(false),
                    "{label}: dismissing switcher must sync Host::SwitcherActive(false)"
                ),
                _ => {}
            }
        }

        // 2. Real-UI & Chromium-event evaluation across EVERY route for `b`.
        let mut cells: Vec<(&'static str, RealCell)> = Vec::new();
        for &route in real_routes_for(b) {
            let (mut r_rt, r_replay, rects) = setup_real_ui();
            open_via_real_ui(&mut r_rt, &r_replay, &rects, a);
            assert!(a.is_active(&r_rt.state), "real-UI setup failed for {a:?}");
            fire_route(&mut r_rt, &r_replay, &rects, route, in_bar_window, held_ctrl);
            assert_state_invariants(&r_rt.state, &format!("real {label} via {route}"));
            let cell = match (a.is_active(&r_rt.state), b.is_active(&r_rt.state)) {
                (true, true) => {
                    if a == Surface::SidebarKeys {
                        assert!(!sidebar_keys::listening(&r_rt.state), "{label} via {route}: paused sidebar_keys must not listen");
                    }
                    RealCell::Overlapped
                }
                (false, true) => RealCell::Replaced,
                (false, false) => RealCell::DismissedOnly,
                (true, false) => RealCell::Blocked,
            };
            cells.push((route, cell));
        }

        let by = |window: bool, cell| cells.iter().any(|(r, c)| *c == cell && r.starts_with("win:") == window);
        let overlapped = by(true, RealCell::Overlapped) || by(false, RealCell::Overlapped);
        let replaced = by(true, RealCell::Replaced) || by(false, RealCell::Replaced);
        let only_the_page_opens_it = !covers_page && real_routes_for(b).iter().all(|r| !r.starts_with("win:"));
        let meant = (a == Surface::SidebarKeys && !sidebar_keys::listening(&rt.state)) || (a == Surface::LinkPreview && b == Surface::ZoomPopover);
        let actual = match (direct_a, direct_b) {
            (true, true) if meant && overlapped => "int",
            (false, false) => "neither",
            _ if overlapped || (direct_a && direct_b) => "both",
            (false, true) if by(true, RealCell::Replaced) || (replaced && only_the_page_opens_it) => "ok",
            (false, true) if replaced => "ok!",
            (false, true) => "ok-",
            _ if replaced => "ok*",
            _ => "ref",
        };
        let expected = expected(a, b);
        assert_ne!(expected, "both", "{label}: no two may be up that were never meant to be");
        if actual != expected {
            mismatches.push(format!("  {label}: `{actual}`, the grid says `{expected}`; direct ({direct_a}, {direct_b}), {cells:?}"));
        }
    }

    assert!(mismatches.is_empty(), "opening over {a:?}:\n{}", mismatches.join("\n"));
}

// One test each, so they run side by side.
#[test] fn matrix_from_bar() { verify_row(Surface::Bar); }
#[test] fn matrix_from_find() { verify_row(Surface::Find); }
#[test] fn matrix_from_confirm() { verify_row(Surface::Confirm); }
#[test] fn matrix_from_switcher() { verify_row(Surface::Switcher); }
#[test] fn matrix_from_tab_menu() { verify_row(Surface::TabMenu); }
#[test] fn matrix_from_page_menu() { verify_row(Surface::PageMenu); }
#[test] fn matrix_from_site_info() { verify_row(Surface::SiteInfo); }
#[test] fn matrix_from_zoom_popover() { verify_row(Surface::ZoomPopover); }
#[test] fn matrix_from_nav_history() { verify_row(Surface::NavHistory); }
#[test] fn matrix_from_link_preview() { verify_row(Surface::LinkPreview); }
#[test] fn matrix_from_sidebar_keys() { verify_row(Surface::SidebarKeys); }
#[test] fn matrix_from_renaming() { verify_row(Surface::Renaming); }
#[test] fn matrix_from_creating_space() { verify_row(Surface::CreatingSpace); }
#[test] fn matrix_from_folder_editor() { verify_row(Surface::FolderEditor); }

// ---- 120-step deterministic multi-surface sequence & zero idle redraws --------------------------

#[test]
fn deterministic_real_ui_surface_sequence_preserves_invariants_and_idle_redraws() {
    let (mut rt, replay, rects) = setup_real_ui();
    let mut opened_page_menus: Vec<u64> = Vec::new();
    let mut opened_preview_keys: Vec<lointain_engine::PageKey> = Vec::new();
    let mut reached: BTreeSet<Surface> = BTreeSet::new();
    let mut next_req: u64 = 100;

    let mut rng: u64 = 0xB1_50FA_CE20_2601;
    let mut next_u64 = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };

    for step in 0..120 {
        let active_tab = rt.state.b.current().active.unwrap();
        let sp2 = rt.state.b.spaces[1].id;
        match next_u64() % 20 {
            0 => send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() }),
            1 => send_key(&mut rt, Key::Command('l'), Mods { cmd: true, ..Mods::default() }),
            2 => send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() }),
            3 => send_key(&mut rt, Key::Command('s'), Mods { cmd: true, alt: true, ..Mods::default() }),
            4 => press(&mut rt, Key::Escape),
            5 => {
                replay.borrow_mut().deliver(Event::SwitcherStep { reverse: false });
                rt.frame(0.05);
            }
            6 => {
                replay.borrow_mut().deliver(Event::SwitcherStep { reverse: false });
                rt.frame(0.20);
            }
            7 => {
                replay.borrow_mut().deliver(Event::SwitcherCancel);
                rt.frame(1.0 / 60.0);
            }
            8 => {
                replay.borrow_mut().deliver(Event::SwitcherCommit);
                rt.frame(1.0 / 60.0);
            }
            9 => {
                next_req += 1;
                opened_page_menus.push(next_req);
                replay.borrow_mut().deliver(Event::PageContextMenu(page_menu_at(next_req, active_tab.0)));
                rt.frame(1.0 / 60.0);
            }
            10 => {
                replay.borrow_mut().deliver(Event::LinkPreview {
                    from: active_tab.into(),
                    url: format!("https://preview.example/{step}"),
                    private: false,
                });
                rt.frame(1.0 / 60.0);
                if let Some(p) = &rt.state.link_preview {
                    opened_preview_keys.push(p.key);
                }
            }
            11 => {
                let r = rect_of(&rt, "site-info-button").unwrap_or(rects.site);
                click_rect(&mut rt, r);
            }
            12 => send_key(&mut rt, Key::Command('='), Mods { cmd: true, ..Mods::default() }),
            13 => {
                let r = rect_of(&rt, "nav-back").unwrap_or(rects.back);
                rt.pointer_move(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
                rt.frame(1.0 / 60.0);
                rt.frame(0.40);
                if let Some(req) = rt.state.nav_history.open.as_ref().map(|m| m.req) {
                    replay.borrow_mut().deliver(Event::NavHistory {
                        tab: active_tab.into(),
                        req,
                        current_index: 1,
                        entries: nav_entries(),
                    });
                    rt.frame(1.0 / 60.0);
                }
            }
            14 => {
                let r = rect_of(&rt, &rects.tab_key).unwrap_or(rects.tab);
                right_click_rect(&mut rt, r);
            }
            15 => {
                let r = rect_of(&rt, "space-name").unwrap_or(rects.space);
                click_rect(&mut rt, r);
            }
            16 => {
                let r = rect_of(&rt, "space-name").unwrap_or(rects.space);
                dbl_click_rect(&mut rt, r);
            }
            17 => {
                let r = rect_of(&rt, "new-space-button").unwrap_or(rects.new_space);
                click_rect(&mut rt, r);
            }
            18 => {
                let r = rect_of(&rt, &rects.folder_key).unwrap_or(rects.folder);
                dbl_click_rect(&mut rt, r);
            }
            _ => {
                // Trigger `MoveBusy` confirmation via cross-jar move + `Event::Busy { busy: true }`.
                rt.state.move_tab_to_space_by_id(active_tab, sp2);
                if let Some(req) = rt.state.pending_move.as_ref().map(|p| p.req) {
                    replay.borrow_mut().deliver(Event::Busy { tab: active_tab.into(), req, busy: true });
                    rt.frame(1.0 / 60.0);
                }
            }
        }
        for &surf in &Surface::ALL {
            if surf.is_active(&rt.state) {
                reached.insert(surf);
            }
        }
        assert_state_invariants(&rt.state, &format!("deterministic real-UI step {step}"));
    }

    // Prove the 120-step sequence actually exercised all 14 interactive surfaces!
    for &surf in &Surface::ALL {
        assert!(reached.contains(&surf), "120-step sequence must reach {surf:?}");
    }

    rt.pointer_move(600.0, 400.0);
    for _ in 0..25 {
        press(&mut rt, Key::Escape);
    }
    for &surf in &Surface::ALL {
        assert!(!surf.is_active(&rt.state), "Escape unwind must clear {surf:?}");
    }

    {
        let r = replay.borrow();
        for req in opened_page_menus {
            let cancels = r.sent.iter().filter(|c| matches!(c, Command::PageMenuCancel { req: q } if *q == req)).count();
            assert_eq!(cancels, 1, "PageContextMenu req={req} must be cancelled exactly once (got {cancels})");
        }
        for key in opened_preview_keys {
            assert!(
                r.sent.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == key)),
                "LinkPreview ephemeral page {key} must be closed"
            );
        }
    }

    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    let before = redraws();
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(redraws(), before, "settled state after 120 real-UI surface steps must have zero idle redraws");
}
