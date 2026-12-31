//! Track B1 — Interactive surface taxonomy and empirically proven 14-surface collision matrix
//! (182 ordered transitions / 91 unordered pairs, tested via BOTH direct `State` calls AND
//! positive-controlled real window/Chromium input routes).
//!
//! Companion module `tests/ui_flows/surface_lifecycle.rs` covers pending-vs-visible phases,
//! full `crate::on_key` Escape precedence + IME preedit guards, dismissal-vs-cancellation
//! cleanup, focus restoration vs quiet teardown, navigation/private teardown, and supporting
//! surfaces.
//!
//! # Complete Surface Taxonomy (14 primary openable + 12 supporting = 26 interactive surfaces)
//!
//! | Surface | Kind | Pending vs Visible | Focus owner & restore target | Chromium / Host cleanup | Escape entry (`lib.rs::on_key`) |
//! |---|---|---|---|---|---|
//! | `bar` (`NewTab`/`Edit`/`SplitWith`/`NewSplit`) | Full-window modal (`bar_window`) | None (`bar.open`) | Bar input; `close_bar` -> `FocusPage` (`from_space_header` -> `FocusUi`) | `sync_bar_overlay`, `suggest::clear` | #3 (`bar::on_key`, pops `BarScope` first) |
//! | `find` (`BarMode::Find`) | Full-window modal (`bar_window`) | None (`bar.open && Find`) | Find input; close -> `FocusPage` | `Command::StopFinding(tab)`, `sync_bar_overlay` | #3 (`bar::on_key` -> `find::close`) |
//! | `confirm` (`SpaceConfirm`) | Full-window modal (`bar_window`) | `pending_move` (2s timeout) -> `MoveBusy` | Confirm overlay; `cancel_confirm` -> `restore_focus` or `FocusPage` + drains `queued_moves` | `sync_bar_overlay`, `next_queued_move` | #1 (`confirm::on_key` -> `cancel_confirm`) |
//! | `switcher` (`Ctrl+Tab`) | Full-window modal (`bar_window`, held while Control is down) | `Armed` (0-180ms, `is_active` true, `is_visible` false) -> `Visible` | Switcher overlay; commit/cancel -> `FocusPage` | `Host::SwitcherActive(false)`, `sync_bar_overlay` | #2 (`switcher::on_key` -> `switcher::cancel`) |
//! | `tab_menu` | Full-window context modal (`bar_window`) | None (`tab_menu.is_some()`) | Menu list; `close_tab_menu(_, true)` -> `restore_focus` (key + keyboard ring); quiet -> none | `sync_bar_overlay`, `hover_preview::on_menu_closed` | #5 (`tab_menu::on_key`, pops appearance/submenu first) |
//! | `page_menu` | Full-window context modal (`bar_window`) | None (`page_menu.is_some()`) | Menu list; close -> page focus | `Command::PageMenuCancel { req }`, `sync_bar_overlay` | #6 (`page_menu::on_key`, pops submenu first) |
//! | `link_preview` | Page-card modal (`preview_window`, covers `s.slot`, sidebar stays clickable) | None (`link_preview.is_some()`) | Preview card; `dismiss_link_preview` -> `FocusPage(source_tab)`; quiet -> none | `Command::CloseTab(preview.key)`, `Host::ShowPreview(None)` | #4 (`link_preview::on_key` -> `dismiss_link_preview`) |
//! | `site_info` | Sidebar-anchored popover | `site_info_req` in flight while `permissions == None` | Popover; Esc -> `tx.focus("site-info-button", true)`; quiet `close_site_info` -> none | `Command::ClosePopover` on open | #11 (`site_info::on_key`, pops `open_perm` / `SiteData` first) |
//! | `zoom_popover` | Sidebar-anchored popover | `dismiss_at` auto-dismiss timer (paused on hover/keyboard) | Popover; Esc -> `tx.focus("zoom-badge", true)` if `focus_visible && !=100%`; quiet -> none | `Host::ZoomPopoverOpen(false)`, hides `revealed_peek` | #12 (`zoom::on_key`) |
//! | `nav_history` | Sidebar-anchored popover | `pending_open` (350ms dwell) -> `open` (`loading: true`) -> loaded items | Popover; keyboard Esc -> `tx.focus("nav-back"\|"nav-forward", true)`; pointer/quiet -> none | `Host::NavHistoryOpen(false)` | #13 (`nav_history::on_key`) |
//! | `sidebar_keys` (`⌥⌘S`) | Sidebar keyboard navigation mode | `paused(s)` (`is_on && !listening`) under menus/popovers/drag | Focused sidebar row; `leave` -> `Back::Page` (`FocusPage`) or `Back::Ui(key)`; `end` -> none | Re-hides auto-opened sidebar on `leave` only | #18 (`sidebar_keys::on_key`, runs after drag unpauses it) |
//! | `renaming` | Inline sidebar editor (with blur-commit + IME guard) | None (`renaming.is_some()`) | `space-rename-input`; Esc (`cancel_space_rename`) -> `tx.focus("space-name", false)` | `Command::FocusUi` on open | #7 (`lib.rs`, guarded by `!ime_preedit`) |
//! | `creating_space` | Inline sidebar editor (no blur-commit, IME guard) | None (`creating_space.is_some()`) | `space-create-input`; Esc (`cancel_new_space`) -> `tx.focus("new-space-button", false)` | `Command::FocusUi` on open | #8 (`lib.rs`, guarded by `!ime_preedit`) |
//! | `folder_editor` | Inline sidebar editor (no blur-commit, **missing** IME guard — B3 target) | None (`folder_editor.is_some()`) | `folder-editor-input`; Esc (`cancel_folder_editor`) -> blurs without explicit restore | `Command::FocusUi` on open | #9 (`lib.rs`, no `ime_preedit` guard today) |
//! | `downloads_drawer` | Supporting non-modal sidebar drawer | None (`downloads_drawer.open`) | Filter input (IME-guarded in `lib.rs`); Esc closes drawer | None | #14 (`lib.rs`, after `nav_history`) |
//! | `open_menu` | Supporting dropdown inside Settings / Welcome / SiteInfo | None (`settings.open_menu` / `site_info.open_perm`) | Dropdown list; Esc returns focus to trigger button | None | Handled inside `site_info::on_key` (#11) / `settings::on_key` (#21) |
//! | `hover_preview` | Supporting transient tooltip | `Pending` (dwell) -> `Visible` | None (pointer-only) | None | #16 (`lib.rs`, only when `is_visible()`) |
//! | `copy_hint` | Supporting transient pill (`⌘C`) | `Pending` (650ms) -> `Visible` | None | None | #15 (`lib.rs`, `Pending` does NOT consume Esc; `Visible` does) |
//! | `peek` (`sidebar_peek`) | Supporting slide-out sidebar overlay | `PendingShow` -> `Visible` / `Sticky` -> `PendingHide` | Held open (`is_held_open`) while sidebar menus/popovers/editors/drag/selection are active | `Host::Peek` / window overlay sync | #20 (`lib.rs`, `sidebar_peek::dismiss`) |
//! | `drag` & `spaces_footer.reorder` | Supporting pointer drag state | Press < 6pt threshold -> active drag | Pointer capture; pauses `sidebar_keys` | `cancel_drag()` | #17 (`lib.rs`, cancels both tab drag and Space reorder) |
//! | `tab_selection` | Supporting multi-tab selection | None (`!tab_selection.is_empty()`) | Sidebar rows; holds `peek` open | `clear_tab_selection()` | #19 (`lib.rs`, after `sidebar_keys`) |
//! | `pills` (`agent_pill`) | Supporting floating pill / expandable card | Collapsed pill -> expanded card (`has_keys`); `uncovered` settle guard after bar close | Card input (IME-guarded); Esc (`give_back`) -> `FocusPage`; `leave_keys` (bar open) -> no `FocusPage` | `Command::FocusPage` on `give_back` | Between #4 and #5 (`agent_pill::key_beside`, gated on `!tab_menu && !page_menu`) |
//! | `welcome` | Supporting onboarding view | None (`welcome.open`) | Onboarding controls; `welcome::on_key` passes Esc through to shortcut recording | None | #10 (`welcome::on_key` before shortcut recording) |
//! | `toast` | Supporting notification banner | Transient timer (4s/7s, paused on hover) vs persistent error | None | `dismiss_toast()` | #23 (`lib.rs`, after `settings::on_key` & `history::on_key`) |
//! | `reports` | Supporting crash/feedback card | Pending send -> sent/error | Card controls | None | Not in `lib.rs::on_key` Esc chain (explicit close button) |
//!
//! # Reconciling the Earlier 31-Pair Exploratory Probe
//!
//! An earlier exploratory probe reported 31 overlapping pairs out of 91 (`C(14, 2)`) when calling
//! direct open methods. Here, exhaustively testing all 182 ordered transitions (`14 × 13`) with
//! both direct `State` calls AND positive-controlled real window/Chromium routes finds **64 ordered
//! direct-call overlaps** across **55 unordered pairs** (the difference vs 31 comes from testing
//! both directions, including all 3 distinct inline editors `renaming`/`creating_space`/`folder_editor`,
//! and using production `press_space_name` + `sidebar_keys::toggle` rather than partial subsets).
//! Every one of the 91 unordered pairs falls into exactly one verified category:
//! - **36 clean pairs**: exclusive or guarded in both directions, zero overlaps.
//! - **6 intentional coexistence pairs**: `sidebar_keys` intentionally pauses (`paused(s)`) under
//!   `switcher`, `tab_menu`, `page_menu`, `site_info`, `zoom_popover`, and `nav_history`.
//! - **0 pure pending-not-visible pairs**: the 14-surface matrix tests visible/open surfaces;
//!   pending-only phases (`nav_history.pending_open`, `site_info_req`, `switcher` Armed,
//!   `copy_hint` Pending, `hover_preview` Pending, `pending_move`) are explicitly verified in
//!   `pending_only_states_interaction_with_visible_overlays` below.
//! - **13 unreachable-in-real-UI pairs**: direct `State` calls overlap, but EVERY positive-controlled
//!   real window/Chromium route (including held-Control during `switcher`!) produces zero overlap.
//! - **36 genuine accidental overlap pairs (Track B2 targets)**: split into **23 window-UI pairs**
//!   (reproducible via clicks, hovers, default shortcuts, or bound keys), **7 immediate Chromium-event
//!   pairs** (from visible page beside a sidebar popover/editor), and **6 late-event race pairs**
//!   (only if an in-flight `ZoomMenu`/`LinkPreview`/`Shortcut` arrives after a page-covering modal opened).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::common::*;
use lointain::nav_history::{self, NavDirection};
use lointain::sidebar_keys;
use lointain::state::{BarMode, State};
use lointain::tab_menu::Section as TabMenuSection;
use lointain_core::Section;
use lointain_core::commands::Action;
use lointain_core::keys::Keymap;
use lointain_engine::seam::{Command, Host, Replay};
use lointain_engine::Event;
use rune::{Key, Mods, Tx};

// ---- Surface enum & dual (direct + positive-controlled real-UI) drivers -------------------------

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

/// 4-way observable state after firing one real-UI or Chromium-event route for `b` while `a` is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RealCell {
    /// `!a && b`: cleanly closed `a` and opened `b`.
    Replaced,
    /// `!a && !b`: e.g. clicking the sidebar through a modal scrim dismissed `a` without opening `b`.
    DismissedOnly,
    /// `a && !b`: guard/key-handler kept `a` open and refused/ignored `b`.
    Blocked,
    /// `a && b`: both surfaces remained active simultaneously.
    Overlapped,
}

/// How an accidental overlap is empirically reproduced in real UI (ranked for Track B2 priority).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    /// Priority 1: Reproduced via real browser-window input (click, double-click, right-click,
    /// hover dwell, default shortcut like `⌘=`, or user-bound `keys.toml` key like `F6`/`F7`).
    WindowUi,
    /// Priority 2: Blocked in the browser window, but reachable via an immediate Chromium event
    /// from the visible web page beside an open sidebar popover or inline editor
    /// (`Event::PageContextMenu`, `LinkPreview`, `SwitcherStep`, `Shortcut`, or `ZoomMenu`).
    CefEvent,
    /// Priority 3: Only reachable if an in-flight / late Chromium event (`ZoomMenu`, `LinkPreview`,
    /// or `Shortcut(page.zoom_in)`) arrives AFTER a page-covering modal (`bar`, `find`, `confirm`,
    /// or held-Control `switcher`) has already opened over the page.
    CefLateEventRace,
}

/// Empirically verified classification of an ordered transition `A -> B` (`A != B`), combining
/// direct `State` calls AND every positive-controlled real-UI / Chromium-event route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// Direct call replaces (`!A && B`), and real UI never overlaps (every real route either
    /// replaces cleanly or dismisses `A` via modal scrim without opening `B`).
    Exclusive {
        /// True when at least one real route cleanly replaced (`!A && B`); false when every real
        /// route was scrim-dismissed (`!A && !B`) or blocked (`A && !B`).
        real_replaces: bool,
    },
    /// Direct call is refused/ended (`A && !B`), and real UI replaces cleanly (`!A && B`) via a
    /// dedicated key handler (specifically `bar`/`find` -> `⌥⌘S` `sidebar_keys`).
    RealReplacesDirectRefused,
    /// Both direct call and every real route keep `A` open and refuse/block `B` (zero overlaps).
    RefusedByGuard,
    /// Intentional coexistence: `sidebar_keys` stays `is_on()` in `paused(s)` (`listening() == false`)
    /// so closing the transient menu/popover restores keyboard control to the sidebar row.
    IntentionalSidebarKeysPause,
    /// Direct `State` call overlaps (`A && B`), but EVERY positive-controlled window and Chromium
    /// route produces zero overlap (scrim-dismissed, blocked, or `renaming` blur-committed).
    UnreachableInRealUi,
    /// Genuine accidental overlap reproduced by BOTH direct calls AND at least one positive-controlled
    /// real input or Chromium event route. Target for Track B2.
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
        s.created.insert(t);
        s.page_jars.insert(t, s.b.tab_jar(t));
        if let Some(tab) = s.b.tab_mut(t) {
            tab.loading = false;
        }
        s.secure.insert(t, true);
        s.nav.entry(t).or_default().back = true;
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
            replay.borrow_mut().deliver(Event::NavHistory { tab: active.0, req, current_index: 1, entries: nav_entries() });
            rt.frame(1.0 / 60.0);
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

/// Every real window-input, bindable-shortcut, and Chromium-event route for opening `b`.
/// Every route listed here is verified by `every_real_ui_route_opens_its_target_from_clean_window`.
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
    held_ctrl: bool,
) {
    let active = rt.state.b.current().active.unwrap();
    let sp2 = rt.state.b.spaces[1].id;
    let m = |base: Mods| Mods { ctrl: base.ctrl || held_ctrl, ..base };
    match route {
        "win:Cmd+T" => send_key(rt, Key::Command('t'), m(Mods { cmd: true, ..Mods::default() })),
        "cef:Shortcut(bar.open)" => {
            replay.borrow_mut().deliver(Event::Shortcut("bar.open".into()));
            rt.frame(1.0 / 60.0);
        }
        "win:Cmd+F" => send_key(rt, Key::Command('f'), m(Mods { cmd: true, ..Mods::default() })),
        "cef:Shortcut(find.open)" => {
            replay.borrow_mut().deliver(Event::Shortcut("find.open".into()));
            rt.frame(1.0 / 60.0);
        }
        "win:Shift+Cmd+W" => send_key(rt, Key::Command('w'), m(Mods { cmd: true, shift: true, ..Mods::default() })),
        "cef:Shortcut(space.let_go)" => {
            replay.borrow_mut().deliver(Event::Shortcut("space.let_go".into()));
            rt.frame(1.0 / 60.0);
        }
        "state+cef:MoveBusy" => {
            // Seed a cross-jar move so Chromium's `Event::Busy { busy: true }` opens `MoveBusy` confirm.
            rt.state.move_tab_to_space_by_id(active, sp2);
            let req = rt.state.pending_move.as_ref().expect("cross-jar move arms pending_move").req;
            replay.borrow_mut().deliver(Event::Busy { tab: active.0, req, busy: true });
            rt.frame(1.0 / 60.0);
        }
        "win:Ctrl+Tab" => {
            send_key(rt, Key::Tab, m(Mods { ctrl: true, ..Mods::default() }));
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
        "win:Cmd+=" => send_key(rt, Key::Command('='), m(Mods { cmd: true, ..Mods::default() })),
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
        "win:FocusBack+ArrowDown" => {
            // Keyboard-focused Back arrow + ArrowDown (with held Control when switcher is open).
            rt.update(|_, tx| tx.focus("nav-back", true));
            rt.frame(1.0 / 60.0);
            send_key(rt, Key::Down, m(Mods::default()));
            if let Some(req) = rt.state.nav_history.open.as_ref().map(|m| m.req) {
                replay.borrow_mut().deliver(Event::NavHistory { tab: active.0, req, current_index: 1, entries: nav_entries() });
                rt.frame(1.0 / 60.0);
            }
        }
        "cef:LinkPreview" => {
            replay.borrow_mut().deliver(Event::LinkPreview { from: active.0, url: "https://example.org/p2".into(), private: false });
            rt.frame(1.0 / 60.0);
        }
        "win:Opt+Cmd+S" => send_key(rt, Key::Command('s'), m(Mods { cmd: true, alt: true, ..Mods::default() })),
        "cef:Shortcut(sidebar.focus)" => {
            replay.borrow_mut().deliver(Event::Shortcut("sidebar.focus".into()));
            rt.frame(1.0 / 60.0);
        }
        "win:DblClickSpaceName" => dbl_click_rect(rt, rects.space),
        "win:BoundKey(space.rename)" => send_key(rt, Key::Function(7), m(Mods::default())),
        "cef:Shortcut(space.rename)" => {
            replay.borrow_mut().deliver(Event::Shortcut("space.rename".into()));
            rt.frame(1.0 / 60.0);
        }
        "win:ClickNewSpace" => click_rect(rt, rects.new_space),
        "win:DblClickFolder" => dbl_click_rect(rt, rects.folder),
        "win:BoundKey(folder.new_regular)" => send_key(rt, Key::Function(6), m(Mods::default())),
        "cef:Shortcut(folder.new_regular)" => {
            replay.borrow_mut().deliver(Event::Shortcut("folder.new_regular".into()));
            rt.frame(1.0 / 60.0);
        }
        other => unreachable!("unknown route {other}"),
    }
}

// ---- Positive control: EVERY real route MUST open its target on a clean window ------------------

#[test]
fn every_real_ui_route_opens_its_target_from_clean_window() {
    for &b in &Surface::ALL {
        let routes = real_routes_for(b);
        assert!(!routes.is_empty(), "{} must declare at least one real trigger route", b.name());
        for &route in routes {
            let (mut rt, replay, rects) = setup_real_ui();
            fire_route(&mut rt, &replay, &rects, route, false);
            assert!(
                b.is_active(&rt.state),
                "POSITIVE CONTROL FAILED: route {route:?} did NOT open {} from a clean window",
                b.name()
            );
            assert_state_invariants(&rt.state, &format!("positive control {} via {route}", b.name()));
        }
    }
}

// ---- Pending-only phases vs visible overlays ----------------------------------------------------

#[test]
fn pending_only_states_interaction_with_visible_overlays() {
    // Proves that pending-not-visible states (`nav_history.pending_open`, `site_info_req`,
    // `switcher` Armed before 180ms reveal, `copy_hint` Pending before 650ms, `hover_preview`
    // Pending before dwell, `pending_move`) are explicitly accounted for and do not create
    // phantom visible collisions with modals.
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

    // 2. `switcher` Armed (before 180ms reveal, `is_active && !is_visible`) -> `bar` cancels it cleanly.
    replay.borrow_mut().deliver(Event::SwitcherStep { reverse: false });
    rt.frame(0.05);
    assert!(rt.state.switcher.is_active() && !rt.state.switcher.is_visible());
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open && !rt.state.switcher.is_active());
    press(&mut rt, Key::Escape);

    // 3. `copy_hint` Pending (before 650ms) -> `bar` dismisses it quietly.
    rt.update(|s, tx| lointain::copy_hint::on_hover(s, true, tx));
    assert!(rt.state.copy_hint.is_pending() && !rt.state.copy_hint.is_visible());
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    assert!(rt.state.bar.open && !rt.state.copy_hint.is_active());
    press(&mut rt, Key::Escape);

    // 4. `hover_preview` Pending -> `bar` hard-dismisses it.
    rt.update(|s, tx| lointain::hover_preview::on_enter(s, other_tab, tx));
    assert!(rt.state.hover_preview.is_pending() && !rt.state.hover_preview.is_visible());
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    rt.frame(0.5);
    assert!(rt.state.bar.open && !rt.state.hover_preview.is_visible());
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
        tab: active.0,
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
    replay.borrow_mut().deliver(Event::Busy { tab: active.0, req: move_req, busy: true });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm.is_some() && !rt.state.bar.open);
}

// ---- Empirically verified 182-transition classification -----------------------------------------

fn expected_outcome(a: Surface, b: Surface) -> Outcome {
    use Outcome::*;
    use Reach::*;
    use Surface::*;
    match (a, b) {
        // ---- Real UI replaces cleanly while raw direct `sidebar_keys::toggle` is ended by poll (2) ----
        // `bar::field_key` and `find::field_key` intercept `sidebar.focus` (`⌥⌘S`) and close bar/find first!
        (Bar | Find, SidebarKeys) => RealReplacesDirectRefused,

        // ---- Both direct call and every real route keep `A` open and refuse/block `B` (8) ----
        (Bar | Find, NavHistory | Renaming) => RefusedByGuard,
        (Confirm | Renaming | CreatingSpace | FolderEditor, SidebarKeys) => RefusedByGuard,

        // ---- Intentional coexistence (6) ----
        (SidebarKeys, Switcher | TabMenu | PageMenu | SiteInfo | ZoomPopover | NavHistory) => {
            IntentionalSidebarKeysPause
        }

        // ---- Direct-call overlap ONLY — zero overlap on ALL positive-controlled real routes (14) ----
        // Note: `Switcher` holds Control while open (`FlagsChanged` commits on release), so
        // `FocusBack+ArrowDown` sends `Ctrl+Down` and `HoverBack350ms` is blocked by the scrim.
        (Bar | Find, SiteInfo | CreatingSpace) => UnreachableInRealUi,
        (Confirm, SiteInfo | NavHistory | Renaming | CreatingSpace) => UnreachableInRealUi,
        (Switcher, SiteInfo | NavHistory) => UnreachableInRealUi,
        (PageMenu, SiteInfo | NavHistory) => UnreachableInRealUi,
        (Renaming, SiteInfo | PageMenu) => UnreachableInRealUi,

        // ---- Priority 1: Genuine accidental overlaps via browser-window UI / bound keys (25) ----
        // 1. Default `⌘=` reaches `zoom_popover` from `confirm`, `page_menu`, `link_preview`:
        (Confirm | PageMenu | LinkPreview, ZoomPopover) => AccidentalOverlapB2(WindowUi),
        // 2. Bindable `folder.new_regular` (`F6`) reaches `folder_editor` from `bar`, `find`, `confirm`
        //    (and double-click folder reaches it from `zoom_popover`, `nav_history`, `link_preview`;
        //    `switcher -> folder_editor` is cleanly replaced because `start_folder_editor` calls `switcher::dismiss_quiet`):
        (Bar | Find | Confirm | ZoomPopover | NavHistory | LinkPreview, FolderEditor) => {
            AccidentalOverlapB2(WindowUi)
        }
        // 3. `link_preview` leaves sidebar clickable for `renaming` and `creating_space`:
        (LinkPreview, Renaming | CreatingSpace) => AccidentalOverlapB2(WindowUi),
        // 4. `tab_menu` (`open_menu_beside`) forgot `zoom_popover`, `nav_history`, `link_preview`, `folder_editor`:
        (ZoomPopover | NavHistory | LinkPreview | FolderEditor, TabMenu) => AccidentalOverlapB2(WindowUi),
        // 5. `site_info` forgot `nav_history`, `link_preview`, `creating_space`, `folder_editor`:
        (NavHistory | LinkPreview | CreatingSpace | FolderEditor, SiteInfo) => AccidentalOverlapB2(WindowUi),
        // 6. `zoom_popover` (click `zoom-badge`) forgot `creating_space`, `folder_editor`:
        (CreatingSpace | FolderEditor, ZoomPopover) => AccidentalOverlapB2(WindowUi),
        // 7. `nav_history` (350ms hover on `nav-back`) forgot `link_preview` and all 3 inline editors:
        (LinkPreview | Renaming | CreatingSpace | FolderEditor, NavHistory) => AccidentalOverlapB2(WindowUi),

        // ---- Priority 2: Genuine accidental overlaps via immediate Chromium events beside sidebar (13) ----
        // 1. `Event::LinkPreview` from visible page while sidebar popover/editor is open:
        (NavHistory | Renaming | CreatingSpace | FolderEditor, LinkPreview) => AccidentalOverlapB2(CefEvent),
        // 2. `Event::PageContextMenu` forgot `site_info`, `creating_space`, `folder_editor`:
        (SiteInfo | CreatingSpace | FolderEditor, PageMenu) => AccidentalOverlapB2(CefEvent),
        // 3. `Event::SwitcherStep` forgot all 3 inline editors:
        (Renaming | CreatingSpace | FolderEditor, Switcher) => AccidentalOverlapB2(CefEvent),
        // 4. `renaming` blurs on `ClickZoomBadge` and blocks `⌘=`, but page `Shortcut(page.zoom_in)` / `ZoomMenu` overlaps:
        (Renaming, ZoomPopover) => AccidentalOverlapB2(CefEvent),
        // 5. `folder_editor` blocks window `⌘T`/`⌘F`, but page `Event::Shortcut(bar.open|find.open)` overlaps:
        (FolderEditor, Bar | Find) => AccidentalOverlapB2(CefEvent),

        // ---- Priority 3: Accidental overlaps requiring an in-flight / late Chromium event race (6) ----
        // Page-covering modal (`bar`, `find`, `confirm`, or held-Control `switcher`) already opened
        // before a late `ZoomMenu`, `LinkPreview`, or `Shortcut(page.zoom_in)` arrived from Chromium:
        (Bar | Find | Switcher, ZoomPopover) => AccidentalOverlapB2(CefLateEventRace),
        (Bar | Find | Confirm, LinkPreview) => AccidentalOverlapB2(CefLateEventRace),

        // ---- Cleanly exclusive on direct calls, NEVER overlapping in real UI (108: 96 replace, 12 scrim/blocked) ----
        // Where a modal scrim catches sidebar clicks (`DismissedOnly`) or `site_info` / `tab_menu` /
        // `sidebar_keys` blocks the clicked/hovered control (`Blocked`) instead of replacing in one step:
        (Bar | Find | Confirm | Switcher | PageMenu | SiteInfo, TabMenu) => Exclusive { real_replaces: false },
        (Switcher | TabMenu | PageMenu | SidebarKeys, CreatingSpace) => Exclusive { real_replaces: false },
        (TabMenu, SiteInfo | NavHistory) => Exclusive { real_replaces: false },
        _ => Exclusive { real_replaces: true },
    }
}

/// Evaluates all 13 transitions starting from `a` across BOTH direct API calls and all
/// positive-controlled real-UI / Chromium-event routes, asserting every single transition matches
/// `expected_outcome` and emits mandatory cleanup when dismissed.
fn verify_row(a: Surface) {
    let held_ctrl = a == Surface::Switcher;
    let covers_page = matches!(a, Surface::Bar | Surface::Find | Surface::Confirm | Surface::Switcher);
    for &b in &Surface::ALL {
        if a == b {
            continue;
        }
        let label = format!("{} -> {}", a.name(), b.name());

        // 1. Direct API transition + mandatory Chromium / Host cleanup.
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

        // 2. Real-UI & Chromium-event evaluation across EVERY positive-controlled route for `b`.
        let mut cells: Vec<(&'static str, RealCell)> = Vec::new();
        for &route in real_routes_for(b) {
            let (mut r_rt, r_replay, rects) = setup_real_ui();
            open_via_real_ui(&mut r_rt, &r_replay, &rects, a);
            assert!(a.is_active(&r_rt.state), "real-UI setup failed for {}", a.name());
            fire_route(&mut r_rt, &r_replay, &rects, route, held_ctrl);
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

        let win_overlap = cells.iter().any(|(r, c)| *c == RealCell::Overlapped && r.starts_with("win:"));
        let any_overlap = cells.iter().any(|(_, c)| *c == RealCell::Overlapped);
        let any_replaced = cells.iter().any(|(_, c)| *c == RealCell::Replaced);

        let actual = if !direct_a && direct_b {
            assert!(!any_overlap, "{label}: exclusive direct transition overlapped via real UI: {cells:?}");
            Outcome::Exclusive { real_replaces: any_replaced }
        } else if direct_a && !direct_b {
            assert!(!any_overlap, "{label}: refused direct transition overlapped via real UI: {cells:?}");
            if any_replaced {
                Outcome::RealReplacesDirectRefused
            } else {
                Outcome::RefusedByGuard
            }
        } else if a == Surface::SidebarKeys && !sidebar_keys::listening(&rt.state) {
            assert!(any_overlap, "{label}: intentional sidebar_keys pause should be reachable: {cells:?}");
            Outcome::IntentionalSidebarKeysPause
        } else if win_overlap {
            Outcome::AccidentalOverlapB2(Reach::WindowUi)
        } else if any_overlap {
            if covers_page {
                Outcome::AccidentalOverlapB2(Reach::CefLateEventRace)
            } else {
                Outcome::AccidentalOverlapB2(Reach::CefEvent)
            }
        } else {
            Outcome::UnreachableInRealUi
        };

        let expected = expected_outcome(a, b);
        assert_eq!(
            actual, expected,
            "{label}: empirical classification mismatch (direct=({direct_a},{direct_b}), real_cells={cells:?})"
        );
    }
}

// 14 parallel per-surface matrix tests so `cargo test` runs all 182 transitions concurrently!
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

#[test]
fn matrix_91_unordered_pair_summary() {
    // Aggregate exact totals across all 182 transitions and C(14, 2) = 91 unordered pairs.
    // Every single entry in `expected_outcome` is empirically verified by the 14 `matrix_from_*` tests above.
    let mut ord: BTreeMap<&'static str, usize> = BTreeMap::new();
    for &a in &Surface::ALL {
        for &b in &Surface::ALL {
            if a == b {
                continue;
            }
            let k = match expected_outcome(a, b) {
                Outcome::Exclusive { real_replaces: true } => "exclusive_replaces",
                Outcome::Exclusive { real_replaces: false } => "exclusive_scrim_dismiss_only",
                Outcome::RealReplacesDirectRefused => "real_replaces_direct_refused",
                Outcome::RefusedByGuard => "refused",
                Outcome::IntentionalSidebarKeysPause => "intentional_pause",
                Outcome::UnreachableInRealUi => "unreachable_real_ui",
                Outcome::AccidentalOverlapB2(Reach::WindowUi) => "accidental_window_ui",
                Outcome::AccidentalOverlapB2(Reach::CefEvent) => "accidental_cef_event",
                Outcome::AccidentalOverlapB2(Reach::CefLateEventRace) => "accidental_cef_late_race",
            };
            *ord.entry(k).or_default() += 1;
        }
    }
    assert_eq!(ord.values().sum::<usize>(), 182);
    assert_eq!(ord["exclusive_replaces"], 96);
    assert_eq!(ord["exclusive_scrim_dismiss_only"], 12);
    assert_eq!(ord["real_replaces_direct_refused"], 2);
    assert_eq!(ord["refused"], 8);
    assert_eq!(ord["intentional_pause"], 6);
    assert_eq!(ord["unreachable_real_ui"], 14);
    assert_eq!(ord["accidental_window_ui"], 25);
    assert_eq!(ord["accidental_cef_event"], 13);
    assert_eq!(ord["accidental_cef_late_race"], 6);

    let (mut clean_both, mut pause_only, mut unreachable_only, mut accidental_win, mut accidental_cef, mut accidental_late, mut asymmetric_b2) =
        (0usize, 0, 0, 0, 0, 0, 0);
    for (i, &a) in Surface::ALL.iter().enumerate() {
        for &b in &Surface::ALL[i + 1..] {
            let ab = expected_outcome(a, b);
            let ba = expected_outcome(b, a);
            let is_win = |o| o == Outcome::AccidentalOverlapB2(Reach::WindowUi);
            let is_cef = |o| o == Outcome::AccidentalOverlapB2(Reach::CefEvent);
            let is_late = |o| o == Outcome::AccidentalOverlapB2(Reach::CefLateEventRace);
            let is_acc = |o| is_win(o) || is_cef(o) || is_late(o);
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
            } else if is_late(ab) || is_late(ba) {
                accidental_late += 1;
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
    assert_eq!(clean_both + pause_only + unreachable_only + accidental_win + accidental_cef + accidental_late, 91);
    assert_eq!(clean_both, 36);
    assert_eq!(pause_only, 6);
    assert_eq!(unreachable_only, 13);
    assert_eq!(accidental_win, 23);
    assert_eq!(accidental_cef, 7);
    assert_eq!(accidental_late, 6);
    assert_eq!(accidental_win + accidental_cef + accidental_late, 36);
    assert_eq!(asymmetric_b2, 28);
}

// ---- Real-shortcut & scene-helper contrasts -----------------------------------------------------

#[test]
fn real_shortcut_transitions_and_scene_helper_contrasts() {
    // 1. `find` -> real `⌥⌘S` cleanly closes Find (`StopFinding`) and enters `sidebar_keys`.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let active_tab = rt.state.b.current().active.unwrap();
        send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() });
        type_text(&mut rt, "hello");
        assert!(rt.state.bar.open && rt.state.bar.mode == BarMode::Find);
        send_key(&mut rt, Key::Command('s'), Mods { cmd: true, alt: true, ..Mods::default() });
        assert!(!rt.state.bar.open && rt.state.sidebar_keys.is_on());
        assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::StopFinding(t) if *t == active_tab.0)));
    }

    // 2. `bar` blocks real `⌘=` (both window key and page `Event::Shortcut("page.zoom_in")`) from
    //    revealing `zoom_popover`.
    {
        let (mut rt, replay, _rects) = setup_real_ui();
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.bar.open);
        send_key(&mut rt, Key::Command('='), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.zoom_popover.is_none());
        replay.borrow_mut().deliver(Event::Shortcut("page.zoom_in".into()));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.zoom_popover.is_none());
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

// ---- 120-step deterministic multi-surface sequence & zero idle redraws --------------------------

#[test]
fn deterministic_real_ui_surface_sequence_preserves_invariants_and_idle_redraws() {
    let (mut rt, replay, rects) = setup_real_ui();
    let mut opened_page_menus: Vec<u64> = Vec::new();
    let mut opened_preview_keys: Vec<u64> = Vec::new();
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
                    from: active_tab.0,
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
                        tab: active_tab.0,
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
                    replay.borrow_mut().deliver(Event::Busy { tab: active_tab.0, req, busy: true });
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
        assert!(reached.contains(&surf), "120-step sequence must reach {}", surf.name());
    }

    rt.pointer_move(600.0, 400.0);
    for _ in 0..25 {
        press(&mut rt, Key::Escape);
    }
    for &surf in &Surface::ALL {
        assert!(!surf.is_active(&rt.state), "Escape unwind must clear {}", surf.name());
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
