//! Surface coordination matrix and taxonomy for `crates/app`.
//!
//! Track B roadmap context: B1 characterized baseline behaviour; B2 (`crates/app/src/surfaces.rs`)
//! introduced the single app-level surface coordinator eliminating all 36 real-UI overlap pairs
//! (`21 WIN + 16 CEF + 11 LATE`) and all 13 `unr` direct-call overlaps; B3 migrates any remaining
//! callers and unifies Escape precedence and focus restoration.
//!
//! Companion module `tests/ui_flows/surface_lifecycle.rs` covers pending-vs-visible phases,
//! full Escape precedence + IME guards, dismissal-vs-cancellation cleanup, per-surface focus
//! restoration, navigation/private teardown, and supporting surfaces.
//!
//! # 14x14 Surface Interaction Matrix (source of truth — parsed by `verify_row`)
//!
//! Row = surface A currently open; Column = surface B triggered next (`A -> B`).
//! Every cell is tested via BOTH direct `State` calls AND every real window/Chromium route
//! (each route is verified on a bare window first; keys go through `lointain::bar::on_key` when
//! A lives in `bar_window`, and hold Control when A is `switcher`).
//!
//! Legend:
//! - `.`    same surface (skipped)
//! - `ok`   exclusive: a real window key/click (or visible-page event for `page_menu`/`link_preview`) replaces A cleanly
//! - `ok!`  exclusive via Chromium event only: every window key/click is blocked or dismissed-only (or A covers the page so only a late event replaces A — e.g. `confirm -> bar` must become **refuse** in B2)
//! - `ok-`  exclusive on direct call only: real clicks hit A's backdrop/guard (`DismissedOnly`/`Blocked`)
//! - `ok*`  explicit focus/shortcut replaces: direct/hover refused (`renaming -> nav_history` refuses hover/direct; moving focus to Back blurs/commits rename first, then ArrowDown opens `nav_history`)
//! - `ref`  refused: both direct and real routes keep A open and ignore B
//! - `int`  intended coexistence: `sidebar_keys` pauses under A so closing A returns row focus, or `link_preview` stays open while `zoom_popover` briefly appears on ⌘+/⌘-/⌘0
//! - `unr`  unreachable in real UI: direct call overlaps, but every real route has zero overlap
//! - `WIN`  overlap (P1): reachable via real browser-window input (click, hover, shortcut, bound key)
//! - `CEF`  overlap (P2): reachable via an immediate Chromium event from the visible page beside sidebar
//! - `LATE` overlap (P3): only if a late/in-flight Chromium event arrives after a page-covering modal opened
//!
//! # Intended B2 Policy per Overlap Group
//!
//! | Overlap group | What hurts today | Wanted B2 result |
//! |---|---|---|
//! | Inline editors (`renaming`, `creating_space`, `folder_editor`) <-> sidebar popovers/menus (`site_info`, `zoom_popover`, `nav_history`, `tab_menu`) & page events (`page_menu`, `switcher`, `bar`, `find`) | Popover/menu drops onto the sidebar and collides with the open text field, splitting keyboard focus. Before B2, clicking `site_info`/`new_space`/`folder` committed a half-typed Space name while right-clicking a tab or a page shortcut discarded it. | **In-place editors commit, New Space cancels, Back/Forward hover refuses**: opening a menu/modal/other popover or switching tabs/Spaces commits a non-empty `renaming`/`folder_editor` edit into its own Space (cancelling if empty; on duplicate folder names, same-Space modals/drawers and `TabSwitch` keep the editor and its inline error open while `SpaceSwitch` and competing sidebar popovers/editors close it with an honest notice) and cancels `creating_space` quietly (zero phantom Spaces); `nav_history` is refused while any inline editor is active so resting the pointer on Back/Forward never steals typing focus. |
//! | Sidebar popovers (`zoom_popover`, `nav_history`, `site_info`) <-> other popovers & menus (`tab_menu`, `page_menu`, `site_info`) | Two popovers or a popover plus a context menu stay open together with competing Escape/focus targets. | **Replace**: at most one sidebar popover or context menu at a time; opening a new one closes the previous quietly with its cleanup (`Host::*`, `PageMenuCancel`). |
//! | `link_preview` <-> sidebar menus, popovers, and inline editors (`tab_menu`, `site_info`, `zoom_popover`, `nav_history`, `renaming`, `creating_space`, `folder_editor`) | Opening a sidebar menu or editor beside `link_preview` left Escape closing the preview instead of the sidebar menu/editor just opened; conversely, zooming (`⌘=`/`⌘-`/`⌘0`) or accidentally resting the pointer on Back for 350ms must not throw away an open preview. | **Replace on explicit actions; preserve on zoom & Back hover**: explicit clicks (`tab_menu`, `site_info`, inline editors) close `link_preview` quietly (`Command::CloseTab`), `zoom_popover` coexists briefly (`int`), and `nav_history` hover is refused (`ref`) while `link_preview` is open; opening `link_preview` closes open popovers/editors. |
//! | Late/in-flight Chromium events (`ZoomMenu`, `LinkPreview`, `Shortcut`) while a page-covering modal (`bar`, `find`, `confirm`, `switcher`, `page_menu`) is open (`LATE` and `confirm` `ok!` rows) | A late event from the page can pop `zoom_popover`/`link_preview`/`folder_editor` beside a full-window modal or discard an active `confirm` prompt (`confirm -> bar/find/switcher/link_preview`). | **Refuse**: drop late Chromium events while any page-covering modal (`bar`, `find`, `confirm`, `switcher`, `page_menu`) owns the window. Explicit `PageMenu -> ZoomControls` already closes `page_menu` before opening zoom. |
//!
//! # Reconciling the Earlier 31-Pair Exploratory Probe
//!
//! An earlier exploratory probe reported 31 overlapping pairs out of 91 (`C(14, 2)`) from direct
//! open calls. Testing all 182 ordered transitions (`14 x 13`) across all 14 openable surfaces
//! (including all 3 distinct inline editors `renaming`, `creating_space`, `folder_editor`) finds
//! 64 ordered direct-call overlaps across 55 unordered pairs: 6 intended `sidebar_keys` pauses,
//! 13 unreachable-in-real-UI pairs, 0 pure pending-only pairs (pending phases are checked in
//! `pending_only_states_interaction_with_visible_overlays`), and 36 overlap pairs for B2.
//!
//! # Complete Surface Taxonomy (14 primary + 12 supporting = 26 interactive surfaces)
//!
//! | Surface | Kind | Pending vs Visible | Focus owner & restore target | Chromium / Host cleanup | Effective Escape order (`on_key`) |
//! |---|---|---|---|---|---|
//! | `bar` (`NewTab`/`Edit`/`SplitWith`/`NewSplit`) | Full-window modal (`bar_window`) | None (`bar.open`) | Bar input; `close_bar` -> `FocusPage` (`from_space_header` -> `FocusUi`) | `sync_bar_overlay`, `suggest::clear` | #3 (`bar::on_key`, pops `BarScope` first) |
//! | `find` (`BarMode::Find`) | Full-window modal (`bar_window`) | None (`bar.open && Find`) | Find input; close -> `FocusPage` | `Command::StopFinding(tab)`, `sync_bar_overlay` | #3 (`bar::on_key` -> `find::close`) |
//! | `confirm` (`SpaceConfirm`) | Full-window modal (`bar_window`) | `pending_move` (2s timeout) -> `MoveBusy` | Confirm overlay; `cancel_confirm` -> `restore_focus` or `FocusPage` + drains `queued_moves` | `sync_bar_overlay`, `next_queued_move` | #1 (`confirm::on_key` -> `cancel_confirm`) |
//! | `switcher` (`Ctrl+Tab`) | Full-window modal (`bar_window`, held while Control is down) | `Armed` (0-140ms, `is_active && !is_visible`) -> `Visible` | Switcher overlay; commit/cancel -> `FocusPage` | `Host::SwitcherActive(false)`, `sync_bar_overlay` | #2 (`switcher::on_key` -> `switcher::cancel`) |
//! | `tab_menu` | Full-window context modal (`bar_window`) | None (`tab_menu.is_some()`) | Menu list; `close_tab_menu(_, true)` -> `restore_focus` (key + keyboard ring); quiet -> none | `sync_bar_overlay`, `hover_preview::on_menu_closed` | #5 (`tab_menu::on_key`, pops appearance/submenu first) |
//! | `page_menu` | Full-window context modal (`bar_window`) | None (`page_menu.is_some()`) | Menu list; close -> page focus | `Command::PageMenuCancel { req }`, `sync_bar_overlay` | #6 (`page_menu::on_key`, pops submenu first) |
//! | `link_preview` | Page-card modal (`preview_window`, covers `s.slot`) | None (`link_preview.is_some()`) | Preview card; `dismiss_link_preview` -> `FocusPage(source_tab)`; quiet -> none | `Command::CloseTab(preview.key)`, `Host::ShowPreview(None)` | #4 (`link_preview::on_key` -> `dismiss_link_preview`) |
//! | `site_info` | Sidebar-anchored popover | `site_info_req` in flight while `permissions == None` | Popover; Esc -> `tx.focus("site-info-button", true)`; quiet `close_site_info` -> none | `Command::ClosePopover` on open | #13 (`site_info::on_key`, pops `open_perm` / `SiteData` first) |
//! | `zoom_popover` | Sidebar-anchored popover | `dismiss_at` auto-dismiss timer (paused on hover/keyboard) | Popover; Esc -> `tx.focus("zoom-badge", true)` if `focus_visible && !=100%`; quiet -> none | `Host::ZoomPopoverOpen(false)`, hides `revealed_peek` | #14 (`zoom::on_key`) |
//! | `nav_history` | Sidebar-anchored popover | `pending_open` (350ms dwell) -> `open` (`loading: true`) -> loaded items | Popover; keyboard Esc -> `tx.focus("nav-back"\|"nav-forward", true)`; pointer/quiet -> none | `Host::NavHistoryOpen(false)` | #15 (`nav_history::on_key`) |
//! | `sidebar_keys` (`⌥⌘S`) | Sidebar keyboard navigation mode | `paused(s)` (`is_on && !listening`) under menus/popovers/drag | Focused sidebar row; `leave` -> `Back::Page` (`FocusPage`) or `Back::Ui(key)`; `end` -> none | Re-hides auto-opened sidebar on `leave` only | #12 (`surfaces::EscapeLayer::SidebarKeys`, right after `ShortcutRecording` #11 and before `SiteInfo` #13; paused under menus/popovers/drag) |
//! | `renaming` | Inline sidebar editor (blur-commit + IME guard) | None (`renaming.is_some()`) | `space-rename-input`; Esc (`cancel_space_rename`) -> `tx.focus("space-name", false)` | `Command::FocusUi` on open | #8 (`surfaces::EscapeLayer::Renaming`, guarded by `escape_ime_mask`) |
//! | `creating_space` | Inline sidebar editor (no blur-commit, IME guard) | None (`creating_space.is_some()`) | `space-create-input`; Esc (`cancel_new_space`) -> `tx.focus("new-space-button", false)` | `Command::FocusUi` on open | #9 (`surfaces::EscapeLayer::CreatingSpace`, guarded by `escape_ime_mask`) |
//! | `folder_editor` | Inline sidebar editor (no blur-commit; both focused field and window handler guard IME preedit) | None (`folder_editor.is_some()`) | `folder-editor-input`; Esc (`cancel_folder_editor`) -> blurs without explicit restore; kept duplicate draft regains focus when overlying modal closes | `Command::FocusUi` on open | #10 (`surfaces::EscapeLayer::FolderEditor`, guarded by `escape_ime_mask`) |
//! | `downloads_drawer` | Supporting non-modal sidebar drawer | None (`downloads_drawer.open`) | Filter input (IME-guarded in `surfaces.rs`); Esc closes drawer | None | #16 (`surfaces::EscapeLayer::DownloadsDrawer`, after `NavHistory` #15) |
//! | `open_menu` | Supporting dropdown inside Settings / Welcome / SiteInfo | None (`settings.open_menu` / `site_info.open_perm`) | Dropdown list; Esc returns focus to trigger button | None | Handled inside `site_info::on_key` (#13) / `settings::on_key` (#22) |
//! | `hover_preview` | Supporting transient tooltip | `Pending` (dwell) -> `Visible` | None (pointer-only) | None | #18 (`surfaces::EscapeLayer::HoverPreview`, only when `is_visible()`) |
//! | `copy_hint` | Supporting transient pill (`⌘C`) | `Pending` (650ms) -> `Visible` | None | None | #17 (`surfaces::EscapeLayer::CopyHint`, `Pending` does not consume Esc; `Visible` does) |
//! | `peek` (`sidebar_peek`) | Supporting slide-out sidebar overlay | `PendingReveal` (190ms) -> `Visible`/`Sticky` -> `PendingHide` (310ms) | Held open (`is_held_open`) while sidebar menus/popovers/editors/drag/selection are active | `Host::PeekWindow`, `Host::PeekZone` | #21 (`surfaces::EscapeLayer::Peek`, `sidebar_peek::dismiss`) |
//! | `drag` & `spaces_footer.reorder` | Supporting pointer drag state | Press < 6pt threshold -> active drag | Pointer capture; pauses `sidebar_keys` | `cancel_drag()` | #19 (`surfaces::EscapeLayer::Drag`, cancels both tab drag and Space reorder) |
//! | `tab_selection` | Supporting multi-tab selection | None (`!tab_selection.is_empty()`) | Sidebar rows; holds `peek` open | `clear_tab_selection()` | #20 (`surfaces::EscapeLayer::TabSelection`, after `Drag` #19) |
//! | `pills` (`agent_pill`) | Supporting floating pill / expandable card | Collapsed pill -> expanded card (`has_keys`); `uncovered` settle guard after bar close | Card input (IME-guarded in `escape_ime_mask`); Esc (`give_back`) -> `FocusPage`; `leave_keys` (bar open) -> no `FocusPage` | `Command::FocusPage` on `give_back` | #7 (`surfaces::EscapeLayer::AgentPill`, gated on `!tab_menu && !page_menu`) |
//! | `welcome` | Supporting onboarding view | None (`welcome.open`) | Onboarding controls; `welcome::on_key` passes Esc through to shortcut recording | None | Non-Escape between #10 (`FolderEditor`) and #11 (`ShortcutRecording`) |
//! | `toast` | Supporting notification banner | Transient timer (4s/7s, paused on hover) vs persistent error | None | `dismiss_toast()` | #24 (`surfaces::EscapeLayer::Toast`, after `Settings` #22 & `History` #23; `PrivateInfo` is #25) |
//! | `reports` | Supporting crash/feedback card | Pending send -> sent/error | Card controls | None | Own window (`report.rs:1105`): Esc closes an unwritten card; keeps a typed draft |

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
use lointain_engine::Event;
use lointain_engine::seam::{Command, Host, Replay};
use rune::{Key, KeyEvent, Mods, Tx};

/// Single source of truth for all 182 ordered transitions (row A -> col B).
/// Parsed directly by every `matrix_from_*` test and `matrix_grid_is_well_formed_and_consistent`.
/// Post-B2 (`crates/app/src/surfaces.rs`): 0 `WIN`, 0 `CEF`, 0 `LATE`, 0 `unr`; all 6 intentional
/// `sidebar_keys` pause pairs + `link_preview -> zoom_popover` coexistence (`int`) preserved.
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

// ---- Surface enum, Outcome tokens & grid parser -------------------------------------------------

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

/// How an overlap is reached in real UI (ranked for B2 priority).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    /// Priority 1 (`WIN`): browser-window click, double-click, right-click, hover, shortcut, or bound key.
    WindowUi,
    /// Priority 2 (`CEF`): immediate Chromium event from the visible page beside an open sidebar popover/editor.
    CefEvent,
    /// Priority 3 (`LATE`): only if an in-flight/late Chromium event arrives after a page-covering modal opened.
    CefLateEventRace,
}

/// How an exclusive replacement (`!A && B`) is reached in real UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReplaceVia {
    /// `ok`: at least one real window key/click replaces `A` (or `b` is a page-originated event
    /// like `page_menu`/`link_preview` while the page is visible).
    Window,
    /// `ok!`: NO window key/click replaces `A` (all `win:` routes are blocked or dismissed-only),
    /// OR `A` covers the page so only a late Chromium event replaces `A`.
    CefOnly,
    /// `ok-`: direct call replaces `A`; every real route is `DismissedOnly` or `Blocked`.
    DirectOnly,
}

/// Verified classification of an ordered transition `A -> B` (`A != B`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// `ok` (`Window`), `ok!` (`CefOnly`), or `ok-` (`DirectOnly`).
    Exclusive(ReplaceVia),
    /// `ok*`: real `⌥⌘S` closes `bar`/`find` and enters `sidebar_keys`; raw direct toggle ends on poll.
    ShortcutReplaces,
    /// `ref`: direct and real routes keep `A` open and ignore `B`.
    RefusedByGuard,
    /// `int`: `sidebar_keys` stays `is_on()` in `paused(s)` (`listening() == false`).
    IntentionalSidebarKeysPause,
    /// `unr`: direct call overlaps, but every real window/Chromium route has zero overlap.
    UnreachableInRealUi,
    /// `WIN` / `CEF` / `LATE`: overlap reached by both direct calls and at least one real route (B2 target).
    Overlap(Reach),
}

impl Outcome {
    fn token(self) -> &'static str {
        match self {
            Outcome::Exclusive(ReplaceVia::Window) => "ok",
            Outcome::Exclusive(ReplaceVia::CefOnly) => "ok!",
            Outcome::Exclusive(ReplaceVia::DirectOnly) => "ok-",
            Outcome::ShortcutReplaces => "ok*",
            Outcome::RefusedByGuard => "ref",
            Outcome::IntentionalSidebarKeysPause => "int",
            Outcome::UnreachableInRealUi => "unr",
            Outcome::Overlap(Reach::WindowUi) => "WIN",
            Outcome::Overlap(Reach::CefEvent) => "CEF",
            Outcome::Overlap(Reach::CefLateEventRace) => "LATE",
        }
    }

    fn from_token(tok: &str) -> Option<Self> {
        match tok {
            "ok" => Some(Outcome::Exclusive(ReplaceVia::Window)),
            "ok!" => Some(Outcome::Exclusive(ReplaceVia::CefOnly)),
            "ok-" => Some(Outcome::Exclusive(ReplaceVia::DirectOnly)),
            "ok*" => Some(Outcome::ShortcutReplaces),
            "ref" => Some(Outcome::RefusedByGuard),
            "int" => Some(Outcome::IntentionalSidebarKeysPause),
            "unr" => Some(Outcome::UnreachableInRealUi),
            "WIN" => Some(Outcome::Overlap(Reach::WindowUi)),
            "CEF" => Some(Outcome::Overlap(Reach::CefEvent)),
            "LATE" => Some(Outcome::Overlap(Reach::CefLateEventRace)),
            _ => None,
        }
    }

    fn is_overlap(self) -> bool {
        matches!(self, Outcome::Overlap(_))
    }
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

    fn idx(self) -> usize {
        self as usize
    }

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

    fn short(self) -> &'static str {
        match self {
            Surface::Bar => "bar",
            Surface::Find => "find",
            Surface::Confirm => "conf",
            Surface::Switcher => "swit",
            Surface::TabMenu => "tab_",
            Surface::PageMenu => "page",
            Surface::SiteInfo => "site",
            Surface::ZoomPopover => "zoom",
            Surface::NavHistory => "nav_",
            Surface::LinkPreview => "link",
            Surface::SidebarKeys => "side",
            Surface::Renaming => "rena",
            Surface::CreatingSpace => "crea",
            Surface::FolderEditor => "fold",
        }
    }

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
                    rt.state.on_nav_history_event(active_tab.0, open_req, 1, nav_entries());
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

fn parse_surface_grid() -> [[Option<Outcome>; 14]; 14] {
    let mut lines = SURFACE_GRID.lines().map(str::trim).filter(|l| !l.is_empty());
    let header: Vec<&str> = lines.next().expect("SURFACE_GRID header").split_whitespace().collect();
    let expected_header: Vec<&str> = Surface::ALL.iter().map(|s| s.short()).collect();
    assert_eq!(header, expected_header, "SURFACE_GRID column headers must match Surface::ALL");

    let mut grid = [[None; 14]; 14];
    for (row_idx, &row_surf) in Surface::ALL.iter().enumerate() {
        let line = lines.next().unwrap_or_else(|| panic!("missing row for {}", row_surf.name()));
        let mut parts = line.split_whitespace();
        let row_name = parts.next().expect("row name");
        assert_eq!(row_name, row_surf.name(), "SURFACE_GRID row {row_idx} name mismatch");
        let cells: Vec<&str> = parts.collect();
        assert_eq!(cells.len(), 14, "SURFACE_GRID row {} must have 14 cells", row_surf.name());
        for (col_idx, &tok) in cells.iter().enumerate() {
            if row_idx == col_idx {
                assert_eq!(tok, ".", "diagonal cell ({}, {}) must be '.'", row_surf.name(), Surface::ALL[col_idx].name());
            } else {
                grid[row_idx][col_idx] = Some(
                    Outcome::from_token(tok)
                        .unwrap_or_else(|| panic!("unknown token {tok:?} at {} -> {}", row_surf.name(), Surface::ALL[col_idx].name())),
                );
            }
        }
    }
    assert!(lines.next().is_none(), "SURFACE_GRID has unexpected extra rows");
    grid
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
            replay.borrow_mut().deliver(Event::Busy { tab: active.0, req, busy: true });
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
            rt.update(|_, tx| tx.focus("nav-back", true));
            rt.frame(1.0 / 60.0);
            send_win_key(rt, Key::Down, m(Mods::default()), in_bar_window);
            if let Some(req) = rt.state.nav_history.open.as_ref().map(|m| m.req) {
                replay.borrow_mut().deliver(Event::NavHistory { tab: active.0, req, current_index: 1, entries: nav_entries() });
                rt.frame(1.0 / 60.0);
            }
        }
        "cef:LinkPreview" => {
            replay.borrow_mut().deliver(Event::LinkPreview { from: active.0, url: "https://example.org/p2".into(), private: false });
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
        assert!(!routes.is_empty(), "{} must declare at least one real trigger route", b.name());
        for &route in routes {
            let (mut rt, replay, rects) = setup_real_ui();
            fire_route(&mut rt, &replay, &rects, route, false, false);
            assert!(
                b.is_active(&rt.state),
                "bare-window check failed: route {route:?} did NOT open {}",
                b.name()
            );
            assert_state_invariants(&rt.state, &format!("bare-window {} via {route}", b.name()));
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

// ---- Row verifier against SURFACE_GRID (collects ALL mismatches per row) ------------------------

fn verify_row(a: Surface) {
    let grid = parse_surface_grid();
    let in_bar_window = a.in_bar_window();
    let held_ctrl = a == Surface::Switcher;
    let covers_page = in_bar_window;
    let mut mismatches: Vec<String> = Vec::new();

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

        // 2. Real-UI & Chromium-event evaluation across EVERY route for `b`.
        let mut cells: Vec<(&'static str, RealCell)> = Vec::new();
        for &route in real_routes_for(b) {
            let (mut r_rt, r_replay, rects) = setup_real_ui();
            open_via_real_ui(&mut r_rt, &r_replay, &rects, a);
            assert!(a.is_active(&r_rt.state), "real-UI setup failed for {}", a.name());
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

        let has_win_routes = real_routes_for(b).iter().any(|r| r.starts_with("win:"));
        let win_overlap = cells.iter().any(|(r, c)| *c == RealCell::Overlapped && r.starts_with("win:"));
        let any_overlap = cells.iter().any(|(_, c)| *c == RealCell::Overlapped);
        let win_replaced = cells.iter().any(|(r, c)| *c == RealCell::Replaced && r.starts_with("win:"));
        let cef_replaced = cells.iter().any(|(r, c)| *c == RealCell::Replaced && !r.starts_with("win:"));
        let any_replaced = win_replaced || cef_replaced;

        let actual = if !direct_a && direct_b {
            assert!(!any_overlap, "{label}: exclusive direct transition overlapped via real UI: {cells:?}");
            if win_replaced {
                Outcome::Exclusive(ReplaceVia::Window)
            } else if cef_replaced {
                if !has_win_routes && !covers_page {
                    Outcome::Exclusive(ReplaceVia::Window)
                } else {
                    Outcome::Exclusive(ReplaceVia::CefOnly)
                }
            } else {
                Outcome::Exclusive(ReplaceVia::DirectOnly)
            }
        } else if direct_a && !direct_b {
            assert!(!any_overlap, "{label}: refused direct transition overlapped via real UI: {cells:?}");
            if any_replaced {
                Outcome::ShortcutReplaces
            } else {
                Outcome::RefusedByGuard
            }
        } else if (a == Surface::SidebarKeys && !sidebar_keys::listening(&rt.state))
            || (a == Surface::LinkPreview && b == Surface::ZoomPopover)
        {
            assert!(any_overlap, "{label}: intended coexistence should be reachable: {cells:?}");
            Outcome::IntentionalSidebarKeysPause
        } else if win_overlap {
            Outcome::Overlap(Reach::WindowUi)
        } else if any_overlap {
            if covers_page {
                Outcome::Overlap(Reach::CefLateEventRace)
            } else {
                Outcome::Overlap(Reach::CefEvent)
            }
        } else {
            Outcome::UnreachableInRealUi
        };

        let expected = grid[a.idx()][b.idx()].expect("off-diagonal cell");
        if actual != expected {
            let (exp_tok, act_tok) = (expected.token(), actual.token());
            let note = if expected.is_overlap() && !actual.is_overlap() {
                format!(
                    "  IMPROVED: {label} no longer overlaps (now `{act_tok}`, was `{exp_tok}`). If intended, change `{exp_tok}` to `{act_tok}` in SURFACE_GRID. [direct=({direct_a},{direct_b}), real={cells:?}]"
                )
            } else if !expected.is_overlap() && actual.is_overlap() {
                format!(
                    "  NEW OVERLAP: {label} now overlaps (`{act_tok}`, was `{exp_tok}`). Fix the regression or update SURFACE_GRID. [direct=({direct_a},{direct_b}), real={cells:?}]"
                )
            } else {
                format!(
                    "  CHANGED: {label} changed from `{exp_tok}` to `{act_tok}`. If intended, update SURFACE_GRID. [direct=({direct_a},{direct_b}), real={cells:?}]"
                )
            };
            mismatches.push(note);
        }
    }

    assert!(
        mismatches.is_empty(),
        "SURFACE_GRID mismatch in row `{}` ({} change(s)):\n{}",
        a.name(),
        mismatches.len(),
        mismatches.join("\n")
    );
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
fn matrix_grid_is_well_formed_and_consistent() {
    // Counts are derived directly from `SURFACE_GRID` so fixing a B2 overlap only requires editing
    // that cell in `SURFACE_GRID` without chasing separate hard-coded totals.
    let grid = parse_surface_grid();
    let mut directed: BTreeMap<&'static str, usize> = BTreeMap::new();
    for r in 0..14 {
        for c in 0..14 {
            if let Some(o) = grid[r][c] {
                *directed.entry(o.token()).or_default() += 1;
            }
        }
    }
    assert_eq!(directed.values().sum::<usize>(), 182, "14 * 13 = 182 ordered transitions");

    let mut pairs = 0usize;
    let mut pause_pairs = 0usize;
    let mut win_pairs = 0usize;
    let mut cef_pairs = 0usize;
    let mut late_pairs = 0usize;
    for i in 0..14 {
        for j in (i + 1)..14 {
            let ab = grid[i][j].unwrap();
            let ba = grid[j][i].unwrap();
            pairs += 1;
            if ab == Outcome::Overlap(Reach::WindowUi) || ba == Outcome::Overlap(Reach::WindowUi) {
                win_pairs += 1;
            } else if ab == Outcome::Overlap(Reach::CefEvent) || ba == Outcome::Overlap(Reach::CefEvent) {
                cef_pairs += 1;
            } else if ab == Outcome::Overlap(Reach::CefLateEventRace) || ba == Outcome::Overlap(Reach::CefLateEventRace) {
                late_pairs += 1;
            } else if ab == Outcome::IntentionalSidebarKeysPause || ba == Outcome::IntentionalSidebarKeysPause {
                pause_pairs += 1;
            }
        }
    }
    assert_eq!(pairs, 91, "C(14, 2) = 91 unordered pairs");
    // Post-B2 invariants: zero accidental overlaps (WIN/CEF/LATE), zero unreachable direct overlaps (unr),
    // and all 7 intended coexistence pairs (6 `sidebar_keys` pause + `link_preview -> zoom_popover`) preserved.
    assert_eq!(pause_pairs, 7, "6 intentional sidebar_keys pause pairs + 1 link_preview -> zoom_popover coexistence");
    assert_eq!(win_pairs, 0, "B2 coordinator must leave 0 WIN overlap pairs");
    assert_eq!(cef_pairs, 0, "B2 coordinator must leave 0 CEF overlap pairs");
    assert_eq!(late_pairs, 0, "B2 coordinator must leave 0 LATE overlap pairs");
    assert_eq!(directed.get("unr").copied().unwrap_or(0), 0, "B2 coordinator must leave 0 unreachable direct overlaps");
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
        send_win_key(&mut rt, Key::Command('s'), Mods { cmd: true, alt: true, ..Mods::default() }, true);
        assert!(!rt.state.bar.open && rt.state.sidebar_keys.is_on());
        assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::StopFinding(t) if *t == active_tab.0)));
    }

    // 2. `bar` blocks real `⌘=` (both `bar::on_key` and page `Event::Shortcut("page.zoom_in")`)
    //    from revealing `zoom_popover`.
    {
        let (mut rt, replay, _rects) = setup_real_ui();
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.bar.open);
        send_win_key(&mut rt, Key::Command('='), Mods { cmd: true, ..Mods::default() }, true);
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
