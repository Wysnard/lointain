//! Track B1 — Interactive surface taxonomy and empirically proven 14-surface collision matrix
//! (182 ordered transitions / 91 unordered pairs, tested via BOTH direct `State` calls and real
//! window/Chromium input routes).
//!
//! Companion module `tests/ui_flows/surface_lifecycle.rs` covers pending-vs-visible phases,
//! full `crate::on_key` Escape precedence + IME preedit guards, dismissal-vs-cancellation
//! cleanup, focus restoration vs quiet teardown, navigation/private teardown, and supporting
//! surfaces.
//!
//! # Surface Taxonomy (14 primary openable surfaces -> C(14, 2) = 91 unordered pairs)
//!
//! - **Full-window / page-covering modals (`bar_window` & `preview_window`)**:
//!   `bar`, `find`, `confirm`, `switcher`, `tab_menu`, `page_menu`, `link_preview`.
//!   Note: `link_preview` covers only the page card `s.slot`, leaving the sidebar interactive.
//! - **Sidebar-anchored popovers**: `site_info`, `zoom_popover`, `nav_history`.
//! - **Sidebar keyboard navigation**: `sidebar_keys` (`⌥⌘S`). Intentionally pauses (`paused(s)`,
//!   `listening() == false`) under `switcher`, `tab_menu`, `page_menu`, `site_info`, `zoom_popover`,
//!   `nav_history`, and `drag`, and ends on `poll` when overtaken (`bar`, `confirm`, `link_preview`,
//!   inline editors, `downloads_drawer`, `welcome`).
//! - **Inline sidebar editors** (distinct blur/guard semantics — do NOT lump together):
//!   - `renaming`: has `on_focus_within_change` -> `commit_space_rename_from_blur` (so real clicks
//!     on `site-info-button`/`zoom-badge` and opening `page_menu` commit/close rename cleanly;
//!     only async `Event::SwitcherStep`/`LinkPreview`/`Shortcut(page.zoom_in)`/`ZoomMenu` and
//!     non-focusing `nav-back` hover overlap).
//!   - `creating_space`: no blur-commit; sidebar clicks (`site-info-button`, `zoom-badge`, `nav-back`
//!     hover) and async Chromium events overlap. Window `⌘=` / `⌘T` / `⌘F` are blocked by `on_key`.
//!   - `folder_editor`: no blur-commit and missing from `open_bar` / `open_menu_beside` / `open_page_menu`
//!     / `switcher::start` / `open_link_preview` / `start_folder_editor` cleanup lists. Window `⌘T`/`⌘F`/`⌘=`
//!     are blocked by `on_key`, while page-originated `Event::Shortcut` and sidebar clicks/hover overlap.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::common::*;
use lointain::nav_history::{self, NavDirection};
use lointain::sidebar_keys;
use lointain::state::{BarMode, State};
use lointain::tab_menu::Section as TabMenuSection;
use lointain_core::Section;
use lointain_engine::seam::{Command, Host, Replay};
use lointain_engine::{Event, NavHistoryEntry, PageContextMenu};
use rune::{Key, Mods, Tx};

fn page_menu_at(req: u64, tab: u64) -> PageContextMenu {
    PageContextMenu {
        req,
        tab,
        pos: [300.0, 200.0],
        page_x: 300,
        page_y: 200,
        private: false,
        can_back: true,
        can_forward: false,
        is_loading: false,
        zoom_percent: 125,
        zoom_can_in: true,
        zoom_can_out: true,
        page_url: "https://example.com".into(),
        link_url: String::new(),
        source_url: String::new(),
        selection_text: String::new(),
        is_editable: false,
        has_image: false,
        media_type: 0,
        native_items: vec![],
    }
}

fn nav_entries() -> Vec<NavHistoryEntry> {
    vec![
        NavHistoryEntry { id: 1, url: "https://prev.example/".into(), title: "Previous Page".into() },
        NavHistoryEntry { id: 2, url: "https://current.example/".into(), title: "Current Page".into() },
    ]
}

// ---- Surface enum & dual (direct + real-UI) drivers ---------------------------------------------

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

/// How an accidental overlap is actually reachable in real UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    /// Reproducible via real browser-window mouse/keyboard input (click, double-click, right-click,
    /// hover dwell, or window shortcut like `⌘=`).
    WindowUi,
    /// Blocked in the browser window (e.g. `on_key` guard or modal scrim), but reproducible via a
    /// real Chromium-originated event (`Event::PageContextMenu`, `LinkPreview`, `SwitcherStep`,
    /// `Shortcut`, or `ZoomMenu`).
    CefEventOnly,
}

/// Empirically verified classification of an ordered transition `A -> B` (`A != B`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// Opening B cleanly dismissed A (`!A && B`) on direct calls and never overlaps via real input.
    Exclusive,
    /// B was refused or blur-cleared while A stayed active (`A && !B`) on direct calls and never overlaps.
    RefusedByGuard,
    /// Intentional coexistence: `sidebar_keys` stays `is_on()` in `paused(s)` (`listening() == false`)
    /// so closing the transient menu/popover restores keyboard control to the sidebar row.
    IntentionalSidebarKeysPause,
    /// Direct `State` call overlaps (`A && B`), but EVERY real window click/hover/shortcut and
    /// Chromium event produces zero overlap (blocked by full-window modal scrim or `renaming` blur-commit).
    UnreachableInRealUi,
    /// Genuine accidental overlap reproduced by BOTH direct calls AND at least one real input/event route.
    AccidentalOverlapB2(Reach),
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

    fn name(self) -> &'static str {
        match self {
            Surface::Bar => "bar",
            Surface::Find => "find",
            Surface::Confirm => "confirm",
            Surface::Switcher => "switcher",
            Surface::TabMenu => "tab_menu",
            Surface::PageMenu => "page_menu",
            Surface::SiteInfo => "site_info",
            Surface::ZoomPopover => "zoom_popover",
            Surface::NavHistory => "nav_history",
            Surface::LinkPreview => "link_preview",
            Surface::SidebarKeys => "sidebar_keys",
            Surface::Renaming => "renaming",
            Surface::CreatingSpace => "creating_space",
            Surface::FolderEditor => "folder_editor",
        }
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
                let _ = rt.state.open_archive_space_popup(active_space, None, &mut tx);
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
                let _ = rt.state.open_page_menu(page_menu_at(req, active_tab.0), &mut tx);
            }
            Surface::SiteInfo => rt.state.toggle_site_info(&mut tx),
            Surface::ZoomPopover => rt.state.open_zoom_popover(active_tab, false, &mut tx),
            Surface::NavHistory => {
                rt.state.nav.entry(active_tab).or_default().back = true;
                nav_history::open(&mut rt.state, NavDirection::Back, [162.0, 5.0, 28.0, 28.0], false, false, &mut tx);
                if let Some(open_req) = rt.state.nav_history.open.as_ref().map(|m| m.req) {
                    rt.state.on_nav_history_event(active_tab.0, open_req, 1, nav_entries());
                }
            }
            Surface::LinkPreview => {
                rt.state.open_link_preview(Some(active_tab), "https://example.org/preview", false, &mut tx);
            }
            Surface::SidebarKeys => sidebar_keys::toggle(&mut rt.state, &mut tx),
            Surface::Renaming => rt.state.start_space_rename(active_space, &mut tx),
            Surface::CreatingSpace => rt.state.start_new_space(&mut tx),
            Surface::FolderEditor => rt.state.start_folder_editor(None, Section::Regular, vec![], &mut tx),
        }
        rt.frame(1.0 / 60.0);
    }
}

struct RealUiRects {
    site: [f32; 4],
    zoom: [f32; 4],
    back: [f32; 4],
    space: [f32; 4],
    new_space: [f32; 4],
    folder: [f32; 4],
    tab: [f32; 4],
}

fn setup_real_ui() -> (rune::Runtime<State>, Rc<RefCell<Replay>>, RealUiRects) {
    let (engine, replay) = Replay::shared(vec![]);
    let mut s = State::demo();
    s.bar_inline = true;
    s.engine = engine;
    s.set_keymap(Default::default());
    let sp = s.b.active_space;
    let fid = s.b.create_folder(sp, "Work", Section::Regular, &[]).unwrap();
    let active = s.b.current().active.unwrap();
    s.b.tab_mut(active).unwrap().loading = false;
    s.secure.insert(active, true);
    s.nav.entry(active).or_default().back = true;
    s.seed_zoom(125, true, true, false);
    let rt = runtime_for(s, STANDARD);
    let rects = RealUiRects {
        site: rect_of(&rt, "site-info-button").expect("site-info-button"),
        zoom: rect_of(&rt, "zoom-badge").expect("zoom-badge"),
        back: rect_of(&rt, "nav-back").expect("nav-back"),
        space: rect_of(&rt, "space-name").expect("space-name"),
        new_space: rect_of(&rt, "new-space-button").expect("new-space-button"),
        folder: rect_of(&rt, &format!("folder-{}", fid.0)).expect("folder"),
        tab: rect_of(&rt, &format!("tab-{}", active.0)).expect("active tab"),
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

fn open_via_real_ui(rt: &mut rune::Runtime<State>, replay: &Rc<RefCell<Replay>>, rects: &RealUiRects, a: Surface) {
    let active = rt.state.b.current().active.unwrap();
    let sp = rt.state.b.active_space;
    match a {
        Surface::Bar => send_key(rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() }),
        Surface::Find => {
            send_key(rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() });
            type_text(rt, "abc");
        }
        Surface::Confirm => {
            rt.update(|s, tx| {
                assert!(s.open_archive_space_popup(sp, None, tx));
            });
            rt.frame(1.0 / 60.0);
        }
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
            if let Some(req) = rt.state.nav_history.open.as_ref().map(|m| m.req) {
                replay.borrow_mut().deliver(Event::NavHistory { tab: active.0, req, current_index: 1, entries: nav_entries() });
                rt.frame(1.0 / 60.0);
            }
        }
        Surface::LinkPreview => {
            replay.borrow_mut().deliver(Event::LinkPreview { from: active.0, url: "https://example.org/p".into(), private: false });
            rt.frame(1.0 / 60.0);
        }
        Surface::SidebarKeys => send_key(rt, Key::Command('s'), Mods { cmd: true, alt: true, ..Mods::default() }),
        Surface::Renaming => dbl_click_rect(rt, rects.space),
        Surface::CreatingSpace => click_rect(rt, rects.new_space),
        Surface::FolderEditor => dbl_click_rect(rt, rects.folder),
    }
}

fn real_routes_for(b: Surface) -> &'static [&'static str] {
    match b {
        Surface::Bar => &["win:Cmd+T", "cef:Shortcut(bar.open)"],
        Surface::Find => &["win:Cmd+F", "cef:Shortcut(find.open)"],
        Surface::Confirm => &["cef:Busy(MoveBusy)"],
        Surface::Switcher => &["win:Ctrl+Tab", "cef:SwitcherStep"],
        Surface::TabMenu => &["win:RightClickTab", "win:ClickSpaceName"],
        Surface::PageMenu => &["cef:PageContextMenu"],
        Surface::SiteInfo => &["win:ClickSiteInfo"],
        Surface::ZoomPopover => &["win:Cmd+=", "win:ClickZoomBadge", "cef:Shortcut(page.zoom_in)", "cef:ZoomMenu"],
        Surface::NavHistory => &["win:HoverBack350ms"],
        Surface::LinkPreview => &["cef:LinkPreview"],
        Surface::SidebarKeys => &["win:Opt+Cmd+S", "cef:Shortcut(sidebar.focus)"],
        Surface::Renaming => &["win:DblClickSpaceName"],
        Surface::CreatingSpace => &["win:ClickNewSpace"],
        Surface::FolderEditor => &["win:DblClickFolder"],
    }
}

fn fire_route(rt: &mut rune::Runtime<State>, replay: &Rc<RefCell<Replay>>, rects: &RealUiRects, route: &str) {
    let active = rt.state.b.current().active.unwrap();
    let sp2 = rt.state.b.spaces[1].id;
    match route {
        "win:Cmd+T" => send_key(rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() }),
        "cef:Shortcut(bar.open)" => {
            replay.borrow_mut().deliver(Event::Shortcut("bar.open".into()));
            rt.frame(1.0 / 60.0);
        }
        "win:Cmd+F" => send_key(rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() }),
        "cef:Shortcut(find.open)" => {
            replay.borrow_mut().deliver(Event::Shortcut("find.open".into()));
            rt.frame(1.0 / 60.0);
        }
        "cef:Busy(MoveBusy)" => {
            rt.state.move_tab_to_space_by_id(active, sp2);
            if let Some(req) = rt.state.pending_move.as_ref().map(|p| p.req) {
                replay.borrow_mut().deliver(Event::Busy { tab: active.0, req, busy: true });
                rt.frame(1.0 / 60.0);
            }
        }
        "win:Ctrl+Tab" => {
            send_key(rt, Key::Tab, Mods { ctrl: true, ..Mods::default() });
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
        "win:Cmd+=" => send_key(rt, Key::Command('='), Mods { cmd: true, ..Mods::default() }),
        "win:ClickZoomBadge" => click_rect(rt, rects.zoom),
        "cef:Shortcut(page.zoom_in)" => {
            replay.borrow_mut().deliver(Event::Shortcut("page.zoom_in".into()));
            rt.frame(1.0 / 60.0);
        }
        "cef:ZoomMenu" => {
            replay.borrow_mut().deliver(Event::ZoomMenu { tab: active.0 });
            rt.frame(1.0 / 60.0);
        }
        "win:HoverBack350ms" => {
            rt.pointer_move(rects.back[0] + rects.back[2] * 0.5, rects.back[1] + rects.back[3] * 0.5);
            rt.frame(1.0 / 60.0);
            rt.frame(0.40);
            if let Some(req) = rt.state.nav_history.open.as_ref().map(|m| m.req) {
                replay.borrow_mut().deliver(Event::NavHistory { tab: active.0, req, current_index: 1, entries: nav_entries() });
                rt.frame(1.0 / 60.0);
            }
        }
        "cef:LinkPreview" => {
            replay.borrow_mut().deliver(Event::LinkPreview { from: active.0, url: "https://example.org/p2".into(), private: false });
            rt.frame(1.0 / 60.0);
        }
        "win:Opt+Cmd+S" => send_key(rt, Key::Command('s'), Mods { cmd: true, alt: true, ..Mods::default() }),
        "cef:Shortcut(sidebar.focus)" => {
            replay.borrow_mut().deliver(Event::Shortcut("sidebar.focus".into()));
            rt.frame(1.0 / 60.0);
        }
        "win:DblClickSpaceName" => dbl_click_rect(rt, rects.space),
        "win:ClickNewSpace" => click_rect(rt, rects.new_space),
        "win:DblClickFolder" => dbl_click_rect(rt, rects.folder),
        other => unreachable!("unknown route {other}"),
    }
}

// ---- Empirically verified 182-transition & 91-pair classification table -------------------------

fn expected_outcome(a: Surface, b: Surface) -> Outcome {
    use Outcome::*;
    use Reach::*;
    use Surface::*;
    match (a, b) {
        // ---- Explicit refusal / blur guards (10 ordered transitions) ----
        (Bar | Find, NavHistory) => RefusedByGuard,
        (Bar | Find | Confirm | Renaming | CreatingSpace | FolderEditor, SidebarKeys) => RefusedByGuard,
        (Bar | Find, Renaming) => RefusedByGuard,

        // ---- Intentional coexistence (6 ordered transitions) ----
        (SidebarKeys, Switcher | TabMenu | PageMenu | SiteInfo | ZoomPopover | NavHistory) => {
            IntentionalSidebarKeysPause
        }

        // ---- Direct-call overlap ONLY — unreachable via any real window or CEF trigger (17 ordered) ----
        // Full-window modal scrims block sidebar clicks/hover:
        (Bar | Find, SiteInfo | CreatingSpace | FolderEditor) => UnreachableInRealUi,
        (Confirm, SiteInfo | NavHistory | Renaming | CreatingSpace | FolderEditor) => UnreachableInRealUi,
        (Switcher, SiteInfo | NavHistory) => UnreachableInRealUi,
        (PageMenu, SiteInfo | NavHistory) => UnreachableInRealUi,
        // `renaming` has `on_focus_within_change` -> `commit_space_rename_from_blur`, so real clicks
        // on `site-info-button` or opening `page_menu` commit/close rename before overlapping:
        (Renaming, SiteInfo | PageMenu) => UnreachableInRealUi,

        // ---- Genuine accidental overlaps reachable via browser-window UI input (23 ordered) ----
        // 1. `⌘=` reaches `zoom_popover` while `confirm`, `switcher`, `page_menu`, or `link_preview` is open:
        (Confirm | Switcher | PageMenu | LinkPreview, ZoomPopover) => AccidentalOverlapB2(WindowUi),
        // 2. `tab_menu` (`open_menu_beside`) forgot `zoom_popover`, `nav_history`, `link_preview`, `folder_editor`:
        (ZoomPopover | NavHistory | LinkPreview | FolderEditor, TabMenu) => AccidentalOverlapB2(WindowUi),
        // 3. `folder_editor` (double-click folder) forgot `zoom_popover`, `nav_history`, `link_preview`:
        (ZoomPopover | NavHistory | LinkPreview, FolderEditor) => AccidentalOverlapB2(WindowUi),
        // 4. `site_info` (click `site-info-button`) forgot `nav_history`, `link_preview`, `creating_space`, `folder_editor`:
        (NavHistory | LinkPreview | CreatingSpace | FolderEditor, SiteInfo) => AccidentalOverlapB2(WindowUi),
        // 5. `zoom_popover` (click `zoom-badge`, NOT `⌘=` which `on_key` blocks!) forgot `creating_space`, `folder_editor`:
        (CreatingSpace | FolderEditor, ZoomPopover) => AccidentalOverlapB2(WindowUi),
        // 6. `nav_history` (350ms hover on `nav-back`, does not blur inputs!) forgot `link_preview` and all 3 inline editors:
        (LinkPreview | Renaming | CreatingSpace | FolderEditor, NavHistory) => AccidentalOverlapB2(WindowUi),
        // 7. `link_preview` covers only `s.slot`, leaving sidebar clickable for `renaming` and `creating_space`:
        (LinkPreview, Renaming | CreatingSpace) => AccidentalOverlapB2(WindowUi),

        // ---- Genuine accidental overlaps reachable ONLY via Chromium events (18 ordered) ----
        // 1. Async `Event::ZoomMenu` while `bar` or `find` is open (`step_zoom` guards `!bar.open` for `⌘=`):
        (Bar | Find, ZoomPopover) => AccidentalOverlapB2(CefEventOnly),
        // 2. Async `Event::LinkPreview` forgot `bar`, `find`, `confirm`, `nav_history`, and all 3 inline editors:
        (Bar | Find | Confirm | NavHistory | Renaming | CreatingSpace | FolderEditor, LinkPreview) => {
            AccidentalOverlapB2(CefEventOnly)
        }
        // 3. `Event::PageContextMenu` (right-click live page) forgot `site_info`, `creating_space`, `folder_editor`:
        (SiteInfo | CreatingSpace | FolderEditor, PageMenu) => AccidentalOverlapB2(CefEventOnly),
        // 4. `Event::SwitcherStep` forgot all 3 inline editors:
        (Renaming | CreatingSpace | FolderEditor, Switcher) => AccidentalOverlapB2(CefEventOnly),
        // 5. `renaming` blurs on `win:ClickZoomBadge` and blocks `win:Cmd+=`, but `Event::Shortcut(page.zoom_in)` / `ZoomMenu` overlaps:
        (Renaming, ZoomPopover) => AccidentalOverlapB2(CefEventOnly),
        // 6. `folder_editor` blocks window `⌘T`/`⌘F`, but page-originated `Event::Shortcut(bar.open|find.open)` overlaps:
        (FolderEditor, Bar | Find) => AccidentalOverlapB2(CefEventOnly),

        // ---- Cleanly exclusive (108 ordered transitions) ----
        _ => Exclusive,
    }
}

#[test]
fn all_182_direct_and_real_ui_transitions_prove_91_pair_matrix() {
    let mut direct_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut measured: BTreeMap<(Surface, Surface), Outcome> = BTreeMap::new();

    for &a in &Surface::ALL {
        for &b in &Surface::ALL {
            if a == b {
                continue;
            }
            let label = format!("{} -> {}", a.name(), b.name());

            // 1. Direct API transition + mandatory Chromium / Host cleanup check.
            let (engine, replay) = Replay::shared(vec![]);
            let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
            let active_tab = rt.state.b.current().active.unwrap();
            a.open_direct(&mut rt, 1);
            assert!(a.is_active(&rt.state), "direct setup: {} must open", a.name());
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
                        r.sent.iter().any(|c| matches!(c, Command::StopFinding(t) if *t == active_tab.0)),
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

            // 2. Real UI & Chromium-event probe across EVERY route for `b` while `a` is realistically open.
            let mut win_hits = Vec::new();
            let mut cef_hits = Vec::new();
            for &route in real_routes_for(b) {
                let (mut r_rt, r_replay, rects) = setup_real_ui();
                open_via_real_ui(&mut r_rt, &r_replay, &rects, a);
                assert!(a.is_active(&r_rt.state), "real-UI setup failed for {}", a.name());
                fire_route(&mut r_rt, &r_replay, &rects, route);
                assert_state_invariants(&r_rt.state, &format!("real {label} via {route}"));
                if a.is_active(&r_rt.state) && b.is_active(&r_rt.state) {
                    if a == Surface::SidebarKeys {
                        assert!(
                            !sidebar_keys::listening(&r_rt.state),
                            "{label} via {route}: paused sidebar_keys must not listen"
                        );
                    }
                    if route.starts_with("win:") {
                        win_hits.push(route);
                    } else {
                        cef_hits.push(route);
                    }
                }
            }

            // Derive the actual empirical classification from BOTH runs and verify against expected_outcome!
            let actual = if !direct_a && direct_b {
                assert!(win_hits.is_empty() && cef_hits.is_empty(), "{label}: exclusive direct transition overlapped via real UI ({win_hits:?}, {cef_hits:?})");
                Outcome::Exclusive
            } else if direct_a && !direct_b {
                assert!(win_hits.is_empty() && cef_hits.is_empty(), "{label}: refused direct transition overlapped via real UI ({win_hits:?}, {cef_hits:?})");
                Outcome::RefusedByGuard
            } else if a == Surface::SidebarKeys && !sidebar_keys::listening(&rt.state) {
                assert!(!win_hits.is_empty() || !cef_hits.is_empty(), "{label}: intentional sidebar_keys pause should be reachable");
                Outcome::IntentionalSidebarKeysPause
            } else if !win_hits.is_empty() {
                Outcome::AccidentalOverlapB2(Reach::WindowUi)
            } else if !cef_hits.is_empty() {
                Outcome::AccidentalOverlapB2(Reach::CefEventOnly)
            } else {
                Outcome::UnreachableInRealUi
            };

            let expected = expected_outcome(a, b);
            assert_eq!(
                actual, expected,
                "{label}: empirical classification mismatch (direct=({direct_a},{direct_b}), win_hits={win_hits:?}, cef_hits={cef_hits:?})"
            );
            measured.insert((a, b), actual);
            let bucket = match actual {
                Outcome::Exclusive => "exclusive",
                Outcome::RefusedByGuard => "refused",
                Outcome::IntentionalSidebarKeysPause => "intentional_pause",
                Outcome::UnreachableInRealUi => "unreachable_real_ui",
                Outcome::AccidentalOverlapB2(Reach::WindowUi) => "accidental_window_ui",
                Outcome::AccidentalOverlapB2(Reach::CefEventOnly) => "accidental_cef_only",
            };
            *direct_counts.entry(bucket).or_default() += 1;
        }
    }

    // Exact empirically proven totals across all 14 * 13 = 182 ordered transitions:
    assert_eq!(direct_counts.values().sum::<usize>(), 182);
    assert_eq!(direct_counts["exclusive"], 108);
    assert_eq!(direct_counts["refused"], 10);
    assert_eq!(direct_counts["intentional_pause"], 6);
    assert_eq!(direct_counts["unreachable_real_ui"], 17);
    assert_eq!(direct_counts["accidental_window_ui"], 23);
    assert_eq!(direct_counts["accidental_cef_only"], 18);

    // Compute the 91 unordered-pair summary directly from the EMPIRICALLY MEASURED map (not hand-counted!).
    let (mut clean_both, mut pause_only, mut unreachable_only, mut accidental_win, mut accidental_cef, mut asymmetric_b2) =
        (0usize, 0, 0, 0, 0, 0);
    for (i, &a) in Surface::ALL.iter().enumerate() {
        for &b in &Surface::ALL[i + 1..] {
            let ab = measured[&(a, b)];
            let ba = measured[&(b, a)];
            let is_win = |o| o == Outcome::AccidentalOverlapB2(Reach::WindowUi);
            let is_cef = |o| o == Outcome::AccidentalOverlapB2(Reach::CefEventOnly);
            let is_acc = |o| is_win(o) || is_cef(o);
            if is_win(ab) || is_win(ba) {
                accidental_win += 1;
                if is_acc(ab) != is_acc(ba) {
                    asymmetric_b2 += 1;
                }
            } else if is_cef(ab) || is_cef(ba) {
                accidental_cef += 1;
                if is_acc(ab) != is_acc(ba) {
                    asymmetric_b2 += 1;
                }
            } else if ab == Outcome::UnreachableInRealUi || ba == Outcome::UnreachableInRealUi {
                unreachable_only += 1;
            } else if ab == Outcome::IntentionalSidebarKeysPause || ba == Outcome::IntentionalSidebarKeysPause {
                pause_only += 1;
            } else {
                clean_both += 1;
            }
        }
    }
    assert_eq!(clean_both + pause_only + unreachable_only + accidental_win + accidental_cef, 91);
    assert_eq!(clean_both, 36, "36 of 91 unordered pairs are clean in both directions");
    assert_eq!(pause_only, 6, "6 of 91 are intentional sidebar_keys pause");
    assert_eq!(unreachable_only, 14, "14 of 91 overlap ONLY via unreachable direct API calls");
    assert_eq!(accidental_win, 21, "21 of 91 have genuine window-UI reachable accidental overlaps");
    assert_eq!(accidental_cef, 14, "14 of 91 have Chromium-event-only reachable accidental overlaps");
    assert_eq!(accidental_win + accidental_cef, 35, "35 total accidental B2 pairs out of 91");
    assert_eq!(asymmetric_b2, 29, "29 of 35 accidental B2 pairs are asymmetric");
}

// ---- Real-shortcut & scene-helper contrasts -----------------------------------------------------

#[test]
fn real_shortcut_transitions_and_scene_helper_contrasts() {
    // 1. `find` -> real `⌥⌘S` cleanly closes Find (`StopFinding`) and enters `sidebar_keys`
    //    (contrasting with direct `sidebar_keys::toggle` while bar is open).
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let active_tab = rt.state.b.current().active.unwrap();
        send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() });
        type_text(&mut rt, "hello");
        assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find);
        send_key(&mut rt, Key::Command('s'), Mods { cmd: true, alt: true, ..Mods::default() });
        assert!(!rt.state.bar.open, "Opt+Cmd+S closes Find");
        assert!(rt.state.sidebar_keys.is_on(), "Opt+Cmd+S activates sidebar_keys");
        assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::StopFinding(t) if *t == active_tab.0)));
    }

    // 2. `bar` blocks real `⌘=` (both window key and page `Event::Shortcut("page.zoom_in")`) from
    //    revealing `zoom_popover`.
    {
        let (mut rt, replay, _rects) = setup_real_ui();
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.bar.open);
        send_key(&mut rt, Key::Command('='), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.zoom_popover.is_none(), "window Cmd+= does not open zoom_popover while bar is open");
        replay.borrow_mut().deliver(Event::Shortcut("page.zoom_in".into()));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.zoom_popover.is_none(), "page Event::Shortcut(page.zoom_in) does not open zoom_popover while bar is open");
    }

    // 3. `open_tab_menu_at` is a low-level headless scene/test helper that skips cross-surface
    //    teardown (unlike production `open_menu_beside`).
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let mut tx = Tx::default();
        rt.state.toggle_site_info(&mut tx);
        assert!(rt.state.site_info.is_some());
        rt.state.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], format!("tab-{}", tab.0), true);
        assert!(rt.state.tab_menu.is_some() && rt.state.site_info.is_some());
    }
}

// ---- 120-step deterministic real-input sequence & zero idle redraws -----------------------------

#[test]
fn deterministic_real_ui_surface_sequence_preserves_invariants_and_idle_redraws() {
    let (mut rt, replay, rects) = setup_real_ui();
    let mut opened_page_menus: Vec<u64> = Vec::new();
    let mut opened_preview_keys: Vec<u64> = Vec::new();
    let mut next_req: u64 = 100;

    // 100% real window keys, pointer clicks/double-clicks/right-clicks/hover, and Chromium events.
    let mut rng: u64 = 0xB1_50FA_CE20_2601;
    let mut next_u64 = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };

    for step in 0..120 {
        let active_tab = rt.state.b.current().active.unwrap();
        match next_u64() % 18 {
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
                    from: active_tab.0,
                    url: format!("https://preview.example/{step}"),
                    private: false,
                });
                rt.frame(1.0 / 60.0);
                if let Some(p) = &rt.state.link_preview {
                    opened_preview_keys.push(p.key);
                }
            }
            11 => click_rect(&mut rt, rects.site),
            12 => send_key(&mut rt, Key::Command('='), Mods { cmd: true, ..Mods::default() }),
            13 => {
                rt.pointer_move(rects.back[0] + rects.back[2] * 0.5, rects.back[1] + rects.back[3] * 0.5);
                rt.frame(1.0 / 60.0);
                rt.frame(0.40);
                if let Some(req) = rt.state.nav_history.open.as_ref().map(|m| m.req) {
                    replay.borrow_mut().deliver(Event::NavHistory {
                        tab: active_tab.0,
                        req,
                        current_index: 1,
                        entries: nav_entries(),
                    });
                    rt.frame(1.0 / 60.0);
                }
            }
            14 => right_click_rect(&mut rt, rects.tab),
            15 => click_rect(&mut rt, rects.space),
            16 => dbl_click_rect(&mut rt, rects.space),
            _ => click_rect(&mut rt, rects.new_space),
        }
        assert_state_invariants(&rt.state, &format!("deterministic real-UI step {step}"));
    }

    // Move pointer off nav-back so hover timers do not re-arm during unwind, then press Escape.
    rt.pointer_move(600.0, 400.0);
    for _ in 0..25 {
        press(&mut rt, Key::Escape);
    }
    assert!(!rt.state.bar.open);
    assert!(rt.state.confirm.is_none());
    assert!(!rt.state.switcher.is_active());
    assert!(rt.state.tab_menu.is_none());
    assert!(rt.state.page_menu.is_none());
    assert!(rt.state.link_preview.is_none());
    assert!(rt.state.site_info.is_none());
    assert!(rt.state.zoom_popover.is_none());
    assert!(!rt.state.nav_history.is_open());
    assert!(rt.state.renaming.is_none());
    assert!(rt.state.creating_space.is_none());
    assert!(!rt.state.sidebar_keys.is_on());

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
