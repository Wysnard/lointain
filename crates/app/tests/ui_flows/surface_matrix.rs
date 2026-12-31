//! Track B1 — Interactive surface taxonomy, collision matrix, Escape precedence,
//! dismissal vs cancellation cleanup, focus restoration vs quiet teardown,
//! pending vs visible states, and supporting-surface coexistence.
//!
//! This module characterizes current `crates/app` behaviour as an executable specification
//! for Track B2 (surface coordinator) and Track B3 (Escape & focus consolidation).
//!
//! # Surface Taxonomy
//!
//! ## Group A — Full-window / page-covering modals (`bar_window` & `preview_window`)
//! - `bar` (`s.bar.open && mode != Find`): Command bar (`NewTab`, `Edit`, `SplitWith`, `NewSplit`).
//!   Takes keyboard focus (`bar-input`), has full-window scrim, supports nested `BarScope` stack.
//! - `find` (`s.bar.open && mode == Find`): Find in page pill. Shares `bar_window` + `.modal_tx`,
//!   owns Chromium find highlights (`Command::StopFinding(tab)` on close/replace).
//! - `confirm` (`s.confirm.is_some()`): Modal dialog (`Archive`, `DeleteShelved`, `DeleteSpace`,
//!   `EndPrivate`, `SignOut`, `MoveBusy`, `ForgetJars`, `Answer`). Safe default focus on Cancel.
//!   Distinguishes `cancel_confirm` (restores focus + drains `queued_moves`) from
//!   `dismiss_confirm_quiet` (no focus restore; `poll_pending_move` drains once unblocked).
//! - `switcher` (`s.switcher.is_active()`): Ctrl+Tab MRU switcher. Two phases: `Armed` (< 140ms,
//!   invisible, `Host::SwitcherActive(true)`) and `Visible` (>= 140ms, `bar_window` scrim).
//! - `tab_menu` (`s.tab_menu.is_some()`): Sidebar tab/folder/space/selection/section context menu
//!   in `bar_window`. Supports nested submenus and `appearance` custom colour picker.
//! - `page_menu` (`s.page_menu.is_some()`): Chromium page/link context menu in `bar_window`.
//!   Holds CEF callback `req`; every dismissal/replacement MUST send `Command::PageMenuCancel { req }`
//!   (unless Chromium already dismissed via `Event::PageContextMenuDismiss`).
//! - `link_preview` (`s.link_preview.is_some()`): Floating preview card covering ONLY the page card
//!   `s.slot` (NOT the sidebar). Owns ephemeral Chromium page (`TabKey >= LINK_PREVIEW_BASE`) that
//!   MUST be closed via `Command::CloseTab(key)` on dismiss or quiet teardown.
//!
//! ## Group B — Sidebar-anchored popovers (mutually exclusive inside sidebar)
//! - `site_info` (`s.site_info.is_some()`): Site info & permissions panel below address pill.
//!   Tracks monotonic `site_info_req` (`Command::InspectSite`), nested `Step::SiteData` & `open_perm`.
//! - `zoom_popover` (`s.zoom_popover.is_some()`): Page zoom popover below address pill.
//!   Syncs `Host::ZoomPopoverOpen(bool)`, supports manual vs 1.5s `auto_dismiss` and `revealed_peek`.
//! - `nav_history` (`s.nav_history`): Back/Forward stack popover. Three distinct phases:
//!   `pending_open` (350ms hover dwell: `!is_open() && !is_visible()`), `open { loading: true }`
//!   (`is_open() && !is_visible()`, `Command::NavHistory` in flight), and `is_visible()`
//!   (`Host::NavHistoryOpen(true)`).
//!
//! ## Group C — Sidebar keyboard navigation mode
//! - `sidebar_keys` (`s.sidebar_keys.is_on()`): `⌥⌘S` keyboard navigation over sidebar rows.
//!   Intentionally PAUSES (`paused(s)`: stays `is_on()`, `listening() == false`) while sidebar menus
//!   or popovers (`tab_menu`, `page_menu`, `switcher`, `site_info`, `zoom_popover`, `nav_history`,
//!   `drag`) are active so closing them returns control to the row. Automatically ENDS (`overtaken(s)`)
//!   on `poll` when `bar`, `confirm`, `welcome`, `link_preview`, `popover`, `downloads_drawer`, or
//!   any inline editor takes over.
//!
//! ## Group D — Inline sidebar text editors
//! - `renaming` (`s.renaming.is_some()`): Inline Space rename input (IME preedit guarded).
//! - `creating_space` (`s.creating_space.is_some()`): Inline New Space input (IME preedit guarded).
//! - `folder_editor` (`s.folder_editor.is_some()`): Inline folder create/rename input
//!   (currently MISSING IME preedit guard — B3 target).
//!
//! ## Group E — Non-modal & supporting surfaces (coexistence by design unless guarded)
//! - `downloads_drawer`: In-place sidebar drawer; coexists with `bar`/`find`/`confirm`/`toast`.
//! - `open_menu`: Shared dropdown state (`Settings`, `Welcome`, `History`); closed by modals.
//! - `hover_preview`: Click-through tab thumbnail (`Pending` vs `Visible`); Escape suppresses rebound.
//! - `copy_hint`: Noninteractive address copy shortcut hint (`Pending` vs `Visible`).
//! - `peek`: Floating auto-reveal sidebar in focused mode (`Hidden`/`PendingReveal`/`Visible`/`PendingHide`);
//!   intentionally held open by nested sidebar menus/popovers/editors/drag/selection; `dismiss` cascades.
//! - `drag` & `spaces_footer.reorder`: Active drag/reorder; blocks `nav_history` and `peek` reveal.
//! - `tab_selection`: Multi-tab selection + tray; coexists with `tab_menu` (Selection) and `peek`.
//! - `pills`: Agent pill/card over page; coexists visually with page, `toast`, and `bar` (`leave_keys`/`uncovered`).
//! - `welcome`: Full-window onboarding wizard; blocks `sidebar_keys` and `peek`; Escape passes through.
//! - `toast`: Bottom-center notification pill; coexists with overlays; lowest Escape priority before `private_info_open`.
//! - `reports`: Corner feedback/crash card; coexists with modals to preserve draft text.

use std::collections::BTreeMap;

use crate::common::*;
use lointain::nav_history::{self, NavDirection};
use lointain::sidebar_keys;
use lointain::sidebar_peek;
use lointain::state::{BarMode, State};
use lointain::tab_menu::{Section as TabMenuSection, entries as tab_menu_entries};
use lointain_core::Section;
use lointain_engine::seam::{Command, Host, Replay};
use lointain_engine::{Event, NavHistoryEntry, PageContextMenu, PeekSignal, SitePermission};
use rune::{Key, KeyEvent, Mods, Tx};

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
        zoom_percent: 100,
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
        NavHistoryEntry {
            id: 1,
            url: "https://prev.example/".into(),
            title: "Previous Page".into(),
        },
        NavHistoryEntry {
            id: 2,
            url: "https://current.example/".into(),
            title: "Current Page".into(),
        },
    ]
}

// ---- 14-surface collision matrix & exact pair classification ------------------------------------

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

/// Exact classification of an ordered direct-call transition `A -> B` (`A` opened first, then `B`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// Opening B cleanly dismissed A (B is active, A is inactive).
    Exclusive,
    /// B was refused or immediately cleared while A stayed active (`A` on, `B` off).
    RefusedByGuard,
    /// Intentional coexistence: `sidebar_keys` stays `is_on()` in its `paused(s)` state
    /// (`listening() == false`) so closing the sidebar/transient menu/popover restores row control.
    IntentionalSidebarKeysPause,
    /// Direct `State` call overlaps, but in real UI `A` owns a full-window modal scrim/capture
    /// that prevents clicking or hovering `B`. Still worth guarding in B2's coordinator.
    UnreachableDirectOverlap,
    /// Genuine accidental overlap reachable in real UI (via clicks on uncovered sidebar, shortcuts,
    /// or Chromium events like `PageContextMenu` / `LinkPreview` / `SwitcherStep`). Target for B2.
    AccidentalOverlapB2,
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
            Surface::SiteInfo => {
                rt.state.toggle_site_info(&mut tx);
            }
            Surface::ZoomPopover => {
                rt.state.open_zoom_popover(active_tab, false, &mut tx);
            }
            Surface::NavHistory => {
                rt.state.nav.entry(active_tab).or_default().back = true;
                nav_history::open(
                    &mut rt.state,
                    NavDirection::Back,
                    [162.0, 5.0, 28.0, 28.0],
                    false,
                    false,
                    &mut tx,
                );
                // Deliver Chromium's response so nav_history reaches its real visible state
                // (`is_visible() == true` and `Host::NavHistoryOpen(true)`).
                if let Some(open_req) = rt.state.nav_history.open.as_ref().map(|m| m.req) {
                    rt.state.on_nav_history_event(active_tab.0, open_req, 1, nav_entries());
                }
            }
            Surface::LinkPreview => {
                rt.state.open_link_preview(Some(active_tab), "https://example.org/preview", false, &mut tx);
            }
            Surface::SidebarKeys => {
                sidebar_keys::toggle(&mut rt.state, &mut tx);
            }
            Surface::Renaming => {
                rt.state.start_space_rename(active_space, &mut tx);
            }
            Surface::CreatingSpace => {
                rt.state.start_new_space(&mut tx);
            }
            Surface::FolderEditor => {
                rt.state.start_folder_editor(None, Section::Regular, vec![], &mut tx);
            }
        }
        rt.frame(1.0 / 60.0);
    }
}

/// Authoritative classification of all 182 ordered transitions (`a -> b`, `a != b`) across the
/// 14 primary interactive surfaces on current `crates/app`.
fn expected_direct_outcome(a: Surface, b: Surface) -> Outcome {
    use Surface::*;
    match (a, b) {
        // ---- Explicit refusal / blur guards (10 ordered transitions) ----
        // `nav_history::open` explicitly checks `if s.bar.open { close_nav_history(); return; }`.
        (Bar | Find, NavHistory) => Outcome::RefusedByGuard,
        // `sidebar_keys::toggle` refuses `confirm.is_some()`, and `sidebar_keys::poll` immediately
        // ends on `overtaken(s)` for `bar`, `find`, `renaming`, `creating_space`, `folder_editor`.
        (Bar | Find | Confirm | Renaming | CreatingSpace | FolderEditor, SidebarKeys) => Outcome::RefusedByGuard,
        // `bar`/`find` modal focus immediately triggers `on_focus_within_change(false)` ->
        // `commit_space_rename_from_blur` on the next frame.
        (Bar | Find, Renaming) => Outcome::RefusedByGuard,

        // ---- Intentional coexistence (6 ordered transitions) ----
        // `sidebar_keys::paused(s)` intentionally keeps `sidebar_keys.is_on() == true` (with
        // `listening() == false`) while these overlays/menus/popovers are open, so closing them
        // returns keyboard control to the sidebar row.
        (SidebarKeys, Switcher | TabMenu | PageMenu | SiteInfo | ZoomPopover | NavHistory) => {
            Outcome::IntentionalSidebarKeysPause
        }

        // ---- Unreachable via real UI (20 ordered transitions) ----
        // Full-window modal overlays (`bar`, `find`, `confirm`, `switcher`, `page_menu`) capture
        // pointer clicks and hover in real UI, so sidebar button clicks / arrow hover cannot open
        // these surfaces while the modal is up; only direct method calls reach these overlaps.
        // (`bar`/`find` -> `zoom_popover` is also blocked in `step_zoom` via `!self.bar.open`.)
        (Bar | Find, SiteInfo | ZoomPopover | CreatingSpace | FolderEditor) => Outcome::UnreachableDirectOverlap,
        (Confirm, SiteInfo | NavHistory | Renaming | CreatingSpace | FolderEditor) => Outcome::UnreachableDirectOverlap,
        (Switcher, SiteInfo | ZoomPopover | NavHistory) => Outcome::UnreachableDirectOverlap,
        (PageMenu, SiteInfo | ZoomPopover | NavHistory) => Outcome::UnreachableDirectOverlap,

        // ---- Genuine accidental overlaps reachable in real UI / shortcuts / async CEF events (38 ordered transitions) ----
        // 1. `open_bar` (`bar` / `find`) forgot to clear `folder_editor` (reachable via Cmd+T / Cmd+F).
        (FolderEditor, Bar | Find) => Outcome::AccidentalOverlapB2,
        // 2. `confirm` does not block `page.zoom_in/out/reset` shortcuts (`⌘+` opens `zoom_popover`).
        (Confirm, ZoomPopover) => Outcome::AccidentalOverlapB2,
        // 3. `open_link_preview` (reachable via async `Event::LinkPreview`) forgot `bar`/`find`,
        //    `confirm`, `nav_history`, `renaming`, `creating_space`, `folder_editor`.
        (Bar | Find | Confirm | NavHistory | Renaming | CreatingSpace | FolderEditor, LinkPreview) => {
            Outcome::AccidentalOverlapB2
        }
        // 4. `link_preview` only covers the page card `s.slot` (NOT the sidebar!), so clicking
        //    sidebar controls opens `tab_menu`, `site_info`, `zoom_popover`, `nav_history`,
        //    `renaming`, `creating_space`, `folder_editor` beside an active `link_preview`.
        (LinkPreview, TabMenu | SiteInfo | ZoomPopover | NavHistory | Renaming | CreatingSpace | FolderEditor) => {
            Outcome::AccidentalOverlapB2
        }
        // 5. `tab_menu` (`open_menu_beside`) forgot `zoom_popover`, `nav_history`, `folder_editor`.
        (ZoomPopover | NavHistory | FolderEditor, TabMenu) => Outcome::AccidentalOverlapB2,
        // 6. `open_page_menu` (`Event::PageContextMenu` on right-clicking the live page while a
        //    sidebar panel/editor is open) forgot `site_info`, `renaming`, `creating_space`, `folder_editor`.
        (SiteInfo | Renaming | CreatingSpace | FolderEditor, PageMenu) => Outcome::AccidentalOverlapB2,
        // 7. `toggle_site_info` forgot `close_nav_history()` and inline editors.
        (NavHistory | Renaming | CreatingSpace | FolderEditor, SiteInfo) => Outcome::AccidentalOverlapB2,
        // 8. `open_zoom_popover` (reachable via `⌘+` or badge click) forgot inline editors.
        (Renaming | CreatingSpace | FolderEditor, ZoomPopover) => Outcome::AccidentalOverlapB2,
        // 9. `nav_history::open` (reachable via hovering Back arrow) forgot inline editors.
        (Renaming | CreatingSpace | FolderEditor, NavHistory) => Outcome::AccidentalOverlapB2,
        // 10. `start_folder_editor` forgot `close_zoom_popover()` and `close_nav_history()`.
        (ZoomPopover | NavHistory, FolderEditor) => Outcome::AccidentalOverlapB2,
        // 11. `switcher::start` (reachable via `Event::SwitcherStep`) forgot inline editors.
        (Renaming | CreatingSpace | FolderEditor, Switcher) => Outcome::AccidentalOverlapB2,

        // ---- Everything else is cleanly exclusive (108 ordered transitions) ----
        _ => Outcome::Exclusive,
    }
}

#[test]
fn all_182_ordered_transitions_match_classified_matrix_and_emit_cleanup() {
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();

    for &a in &Surface::ALL {
        for &b in &Surface::ALL {
            if a == b {
                continue;
            }
            let (engine, replay) = Replay::shared(vec![]);
            let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
            let active_tab = rt.state.b.current().active.unwrap();

            a.open_direct(&mut rt, 1);
            assert!(a.is_active(&rt.state), "setup: {} must open", a.name());
            let preview_key = rt.state.link_preview.as_ref().map(|p| p.key);

            b.open_direct(&mut rt, 2);

            let a_on = a.is_active(&rt.state);
            let b_on = b.is_active(&rt.state);
            let expected = expected_direct_outcome(a, b);
            let label = format!("{} -> {}", a.name(), b.name());

            match expected {
                Outcome::Exclusive => {
                    assert!(!a_on && b_on, "{label}: expected Exclusive (a_on={a_on}, b_on={b_on})");
                    *counts.entry("exclusive").or_default() += 1;
                }
                Outcome::RefusedByGuard => {
                    assert!(a_on && !b_on, "{label}: expected RefusedByGuard (a_on={a_on}, b_on={b_on})");
                    *counts.entry("refused").or_default() += 1;
                }
                Outcome::IntentionalSidebarKeysPause => {
                    assert!(a_on && b_on, "{label}: expected IntentionalSidebarKeysPause (a_on={a_on}, b_on={b_on})");
                    assert!(
                        !sidebar_keys::listening(&rt.state),
                        "{label}: paused sidebar_keys must NOT be listening while {} is open",
                        b.name()
                    );
                    *counts.entry("intentional_pause").or_default() += 1;
                }
                Outcome::UnreachableDirectOverlap => {
                    assert!(a_on && b_on, "{label}: expected UnreachableDirectOverlap (a_on={a_on}, b_on={b_on})");
                    *counts.entry("unreachable_direct_overlap").or_default() += 1;
                }
                Outcome::AccidentalOverlapB2 => {
                    assert!(a_on && b_on, "{label}: expected AccidentalOverlapB2 (a_on={a_on}, b_on={b_on})");
                    *counts.entry("accidental_overlap_b2").or_default() += 1;
                }
            }

            // Whenever `a` WAS dismissed by `b`, verify its mandatory Chromium / Host cleanup ran.
            if !a_on {
                let r = replay.borrow();
                match a {
                    Surface::PageMenu => {
                        assert!(
                            r.sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 1 })),
                            "{label}: replacing page_menu must send PageMenuCancel {{ req: 1 }}"
                        );
                    }
                    Surface::Find => {
                        assert!(
                            r.sent.iter().any(|c| matches!(c, Command::StopFinding(t) if *t == active_tab.0)),
                            "{label}: replacing find must send StopFinding({})",
                            active_tab.0
                        );
                    }
                    Surface::LinkPreview => {
                        let key = preview_key.expect("link_preview had ephemeral TabKey");
                        assert!(
                            r.sent.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == key)),
                            "{label}: replacing link_preview must close ephemeral page {key}"
                        );
                    }
                    Surface::ZoomPopover => {
                        assert_eq!(
                            r.host.iter().rev().find_map(|h| match h {
                                Host::ZoomPopoverOpen(v) => Some(*v),
                                _ => None,
                            }),
                            Some(false),
                            "{label}: dismissing zoom_popover must sync Host::ZoomPopoverOpen(false)"
                        );
                    }
                    Surface::NavHistory => {
                        assert_eq!(
                            r.host.iter().rev().find_map(|h| match h {
                                Host::NavHistoryOpen(v) => Some(*v),
                                _ => None,
                            }),
                            Some(false),
                            "{label}: dismissing nav_history must sync Host::NavHistoryOpen(false)"
                        );
                    }
                    Surface::Switcher => {
                        assert_eq!(
                            r.host.iter().rev().find_map(|h| match h {
                                Host::SwitcherActive(v) => Some(*v),
                                _ => None,
                            }),
                            Some(false),
                            "{label}: dismissing switcher must sync Host::SwitcherActive(false)"
                        );
                    }
                    _ => {}
                }
            }

            // Browser model invariants and bar-overlay exclusivity MUST hold across all 182 transitions.
            assert_state_invariants(&rt.state, &label);
        }
    }

    // Lock exact totals so any silent shift in B2 is caught intentionally.
    assert_eq!(counts.values().sum::<usize>(), 182, "14 * 13 = 182 ordered transitions");
    assert_eq!(counts["exclusive"], 108);
    assert_eq!(counts["refused"], 10);
    assert_eq!(counts["intentional_pause"], 6);
    assert_eq!(counts["unreachable_direct_overlap"], 19);
    assert_eq!(counts["accidental_overlap_b2"], 39);
}

#[test]
fn real_ui_sequences_separate_reachable_overlaps_from_scrim_blocked_direct_calls() {
    // 1. Real UI scrim test: while Command Bar or Confirm is open, clicking a sidebar control
    //    (site-info-button, new-space-button) hits the modal backdrop and dismisses the modal
    //    instead of opening the sidebar panel/editor.
    {
        let mut rt = main_runtime(|s| {
            let active = s.b.current().active.unwrap();
            s.secure.insert(active, true);
        }, STANDARD);
        let btn = rect_of(&rt, "site-info-button").expect("site-info-button laid out");
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.bar.open);
        click_point(&mut rt, btn[0] + btn[2] * 0.5, btn[1] + btn[3] * 0.5);
        assert!(!rt.state.bar.open, "clicking sidebar while bar is open hits bar scrim and closes bar");
        assert!(rt.state.site_info.is_none(), "bar -> site_info is unreachable via real sidebar click");
    }
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let active_space = rt.state.b.active_space;
        let plus = rect_of(&rt, "new-space-button").expect("new-space-button laid out");
        rt.update(|s, tx| {
            assert!(s.open_archive_space_popup(active_space, None, tx));
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.confirm.is_some());
        click_point(&mut rt, plus[0] + plus[2] * 0.5, plus[1] + plus[3] * 0.5);
        assert!(rt.state.confirm.is_none(), "clicking sidebar while confirm is open hits confirm scrim and cancels confirm");
        assert!(rt.state.creating_space.is_none(), "confirm -> creating_space is unreachable via real sidebar click");
    }

    // 2. Real shortcut test: `bar` -> `⌥⌘S` and `find` -> `⌥⌘S` cleanly close bar/find and enter
    //    `sidebar_keys` (contrasting with raw direct `sidebar_keys::toggle` while bar is open).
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
        assert!(
            replay.borrow().sent.iter().any(|c| matches!(c, Command::StopFinding(t) if *t == active_tab.0)),
            "Find -> Opt+Cmd+S must clear Chromium find highlights"
        );
    }

    // 3. Real UI reachable B2 targets:
    //    (a) `folder_editor` + `Cmd+T`: in the browser window `lib.rs::on_key` returns `false`
    //        early while `folder_editor.is_some()`, blocking window shortcuts; HOWEVER when the
    //        user presses `Cmd+T` in a focused Chromium page (`Event::Key("bar.open")` ->
    //        `State::shortcut`), `open_bar` runs directly and leaves `folder_editor` open behind Bar!
    {
        let (s, r, _g) = replay_state();
        let mut rt = runtime_for(s, STANDARD);
        rt.state.open_tab("https://example.com");
        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.folder_editor.is_some());
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        assert!(!rt.state.bar.open, "window-level Cmd+T is intercepted early by folder_editor guard in lib.rs::on_key");
        // From a focused Chromium page, `Event::Shortcut("bar.open")` routes to `State::shortcut`:
        r.borrow_mut().deliver(Event::Shortcut("bar.open".into()));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.bar.open, "page-originated Event::Shortcut(bar.open) opens Command Bar");
        assert!(
            rt.state.folder_editor.is_some(),
            "CHARACTERIZED B2 TARGET: open_bar forgets to clear folder_editor"
        );
    }

    //    (b) `confirm` -> `⌘+` (zoom shortcut) opens `zoom_popover` behind an active confirmation!
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp = rt.state.b.active_space;
        rt.update(|s, tx| {
            assert!(s.open_archive_space_popup(sp, None, tx));
        });
        rt.frame(1.0 / 60.0);
        send_key(&mut rt, Key::Command('='), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.confirm.is_some());
        assert!(
            rt.state.zoom_popover.is_some(),
            "CHARACTERIZED B2 TARGET: Cmd+= opens zoom_popover even while confirm modal is open"
        );
    }

    //    (c) `site_info` -> Chromium `Event::PageContextMenu` overlaps in real UI.
    {
        let (mut s, r, _g) = replay_state();
        s.open_tab("https://example.com");
        let tab = s.b.current().active.unwrap();
        s.b.tab_mut(tab).unwrap().loading = false;
        s.secure.insert(tab, true);
        let mut rt = runtime_for(s, STANDARD);
        let btn = rect_of(&rt, "site-info-button").expect("site-info-button");
        click_point(&mut rt, btn[0] + btn[2] * 0.5, btn[1] + btn[3] * 0.5);
        assert!(rt.state.site_info.is_some());
        r.borrow_mut().deliver(Event::PageContextMenu(page_menu_at(7, tab.0)));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.page_menu.is_some());
        assert!(
            rt.state.site_info.is_some(),
            "CHARACTERIZED B2 TARGET: Event::PageContextMenu forgets to close site_info"
        );
    }

    //    (d) `link_preview` only covers the page card `s.slot`, so clicking `site-info-button` in
    //        the uncovered sidebar opens `site_info` alongside `link_preview`!
    {
        let mut rt = main_runtime(|s| {
            let active = s.b.current().active.unwrap();
            s.secure.insert(active, true);
        }, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| s.open_link_preview(Some(tab), "https://example.org/doc", false, tx));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.link_preview.is_some());
        let btn = rect_of(&rt, "site-info-button").expect("site-info-button uncovered beside link_preview");
        click_point(&mut rt, btn[0] + btn[2] * 0.5, btn[1] + btn[3] * 0.5);
        assert!(rt.state.site_info.is_some());
        assert!(
            rt.state.link_preview.is_some(),
            "CHARACTERIZED B2 TARGET: clicking sidebar site-info while link_preview is open overlaps both"
        );
    }

    //    (e) `nav_history` -> clicking `site-info-button` leaves `nav_history` open alongside `site_info`.
    {
        let mut rt = main_runtime(|s| {
            let active = s.b.current().active.unwrap();
            s.secure.insert(active, true);
        }, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.state.nav.entry(tab).or_default().back = true;
        rt.update(|s, tx| {
            nav_history::open(s, NavDirection::Back, [162.0, 5.0, 28.0, 28.0], false, false, tx);
            let req = s.nav_history.open.as_ref().unwrap().req;
            s.on_nav_history_event(tab.0, req, 1, nav_entries());
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.nav_history.is_visible());
        let btn = rect_of(&rt, "site-info-button").expect("site-info-button");
        click_point(&mut rt, btn[0] + btn[2] * 0.5, btn[1] + btn[3] * 0.5);
        assert!(rt.state.site_info.is_some());
        assert!(
            rt.state.nav_history.is_visible(),
            "CHARACTERIZED B2 TARGET: toggle_site_info forgets close_nav_history()"
        );
    }

    //    (f) `bar.open` prevents `step_zoom` from revealing `zoom_popover` via real `⌘+` shortcut.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.bar.open);
        rt.update(|s, tx| s.step_zoom(1, true, tx));
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state.zoom_popover.is_none(),
            "step_zoom guards !self.bar.open so bar -> zoom_popover cannot happen via shortcut"
        );
    }
}

// ---- Pending vs visible state lifecycle ---------------------------------------------------------

#[test]
fn pending_vs_visible_states_distinguish_armed_loading_and_shown_phases() {
    // 1. `nav_history`: PendingOpen (350ms dwell) -> Open+Loading -> Visible (`Host::NavHistoryOpen`).
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.state.nav.entry(tab).or_default().back = true;

        // Hover Back arrow: enters `pending_open` only.
        rt.update(|s, tx| nav_history::on_arrow_hover(s, NavDirection::Back, true, true, false, tx));
        assert!(rt.state.nav_history.pending_open.is_some(), "hover arms pending_open");
        assert!(!rt.state.nav_history.is_open(), "pending_open is NOT is_open()");
        assert!(!rt.state.nav_history.is_visible(), "pending_open is NOT is_visible()");
        assert!(
            !replay.borrow().sent.iter().any(|c| matches!(c, Command::NavHistory { .. })),
            "pending_open must not query Chromium before 350ms dwell"
        );

        // `close_nav_history()` cancels pending_open without sending any Host call.
        assert!(rt.state.close_nav_history());
        assert!(rt.state.nav_history.pending_open.is_none());

        // Re-arm and advance past 350ms -> sends `Command::NavHistory`, now `is_open()` but still `!is_visible()`.
        rt.update(|s, tx| nav_history::on_arrow_hover(s, NavDirection::Back, true, true, false, tx));
        rt.frame(0.40);
        assert!(rt.state.nav_history.is_open(), "past dwell: is_open() == true");
        assert!(!rt.state.nav_history.is_visible(), "awaiting Event::NavHistory: is_visible() == false");
        let req = rt.state.nav_history.open.as_ref().unwrap().req;
        assert!(
            replay.borrow().sent.iter().any(|c| matches!(c, Command::NavHistory { tab: t, req: r } if *t == tab.0 && *r == req)),
            "must send Command::NavHistory with matching req"
        );
        assert!(
            !replay.borrow().host.iter().any(|h| matches!(h, Host::NavHistoryOpen(true))),
            "Host::NavHistoryOpen(true) must wait until entries arrive"
        );

        // Stale req is ignored; matching req makes it visible and emits Host::NavHistoryOpen(true).
        assert!(!rt.state.on_nav_history_event(tab.0, req + 99, 1, nav_entries()));
        assert!(!rt.state.nav_history.is_visible());
        assert!(rt.state.on_nav_history_event(tab.0, req, 1, nav_entries()));
        assert!(rt.state.nav_history.is_visible());
        assert!(replay.borrow().host.iter().any(|h| matches!(h, Host::NavHistoryOpen(true))));

        // Closing transitions Host::NavHistoryOpen(false) once.
        assert!(rt.state.close_nav_history());
        assert_eq!(
            replay.borrow().host.iter().rev().find_map(|h| match h {
                Host::NavHistoryOpen(v) => Some(*v),
                _ => None,
            }),
            Some(false)
        );
    }

    // 2. `site_info`: monotonic `site_info_req` + `Command::InspectSite`, drops stale responses.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        rt.update(|s, tx| s.toggle_site_info(tx));
        let req1 = rt.state.site_info_req;
        assert!(req1 >= 1);
        assert!(rt.state.site_info.as_ref().is_some_and(|i| i.req == req1 && i.permissions.is_none()));
        assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::InspectSite { req, .. } if *req == req1)));

        // Close and reopen: `site_info_req` strictly increments so late req1 answers cannot pollute req2.
        rt.update(|s, tx| s.toggle_site_info(tx));
        assert!(rt.state.site_info.is_none());
        rt.update(|s, tx| s.toggle_site_info(tx));
        let req2 = rt.state.site_info_req;
        assert!(req2 > req1);
        assert_eq!(rt.state.site_info.as_ref().unwrap().req, req2);
    }

    // 3. `switcher`: `Armed` (< 140ms: active, not visible, `Host::SwitcherActive(true)`) vs `Visible`.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let original = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| lointain::switcher::step(s, false, tx));
        assert!(rt.state.switcher.is_active(), "armed switcher is active");
        assert!(!rt.state.switcher.is_visible(), "armed switcher is not yet visible");
        assert!(replay.borrow().host.iter().any(|h| matches!(h, Host::SwitcherActive(true))));

        // Quick commit while armed switches tab immediately with zero overlay flash and clears host flag.
        rt.update(|s, tx| lointain::switcher::commit(s, tx));
        assert!(!rt.state.switcher.is_active());
        assert_ne!(rt.state.b.current().active, Some(original));
        assert_eq!(
            replay.borrow().host.iter().rev().find_map(|h| match h {
                Host::SwitcherActive(v) => Some(*v),
                _ => None,
            }),
            Some(false)
        );
    }

    // 4. `copy_hint` vs `hover_preview` pending Escape behaviour in `crate::on_key`:
    //    - `copy_hint` pending (< 650ms): `on_key` clears pending phase AND returns `false`
    //      (does NOT swallow Escape, so a lower-priority toast also dismisses on the same press!).
    //    - `copy_hint` visible (>= 650ms): `on_key` clears visible hint, sets `suppress_rebound`,
    //      and returns `true` (consuming Escape so a lower-priority toast stays alive!).
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.state.notify_success("Toast below pending hint");
        rt.update(|s, tx| lointain::copy_hint::on_hover(s, true, tx));
        assert!(rt.state.copy_hint.is_pending(), "hover arms copy_hint pending");
        assert!(!rt.state.copy_hint.is_visible());
        press(&mut rt, Key::Escape);
        assert!(!rt.state.copy_hint.is_active(), "pending copy_hint cleared on Escape");
        assert!(
            rt.state.visible_toast().is_none(),
            "pending copy_hint does NOT swallow Escape, so lower-priority toast also dismisses"
        );

        // Now test visible copy_hint: Escape consumes the key and preserves the toast below it.
        let active_url = rt.state.b.tab(tab).unwrap().url.clone();
        rt.state.notify_success("Toast below visible hint");
        rt.state.copy_hint.show_for_scene(tab, active_url);
        assert!(rt.state.copy_hint.is_visible());
        press(&mut rt, Key::Escape);
        assert!(!rt.state.copy_hint.is_active(), "Escape dismisses visible copy_hint");
        assert!(
            rt.state.visible_toast().is_some(),
            "visible copy_hint consumes Escape so lower-priority toast stays visible"
        );
    }

    // 5. `zoom_popover` 1.5s `auto_dismiss`: expires when untouched, pauses on `Key::Tab` (`keyboard_active`).
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| s.open_zoom_popover(tab, true, tx));
        assert!(rt.state.zoom_popover.as_ref().is_some_and(|p| p.auto_dismiss));
        rt.frame(1.6);
        assert!(rt.state.zoom_popover.is_none(), "auto_dismiss zoom popover closes after 1.5s");

        rt.update(|s, tx| s.open_zoom_popover(tab, true, tx));
        press(&mut rt, Key::Tab);
        assert!(rt.state.zoom_popover.as_ref().is_some_and(|p| p.keyboard_active && p.dismiss_at.is_none()));
        rt.frame(2.0);
        assert!(rt.state.zoom_popover.is_some(), "keyboard_active pauses zoom popover auto_dismiss");
    }

    // 6. `peek`: `PendingReveal` (190ms) -> `Visible` -> `PendingHide` (310ms) -> `Hidden`.
    {
        let mut rt = main_runtime(|s| {
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        rt.update(|s, tx| {
            sidebar_peek::on_signal(s, PeekSignal::EdgeEnter, tx);
        });
        assert!(rt.state.peek.is_pending_reveal());
        assert!(!rt.state.peek.is_visible());
        rt.frame(0.25);
        assert!(rt.state.peek.is_visible(), "190ms edge dwell reveals peek");
        rt.update(|s, tx| {
            sidebar_peek::on_signal(s, PeekSignal::EdgeLeave, tx);
        });
        assert!(rt.state.peek.is_pending_hide(), "leaving edge enters PendingHide");
        rt.frame(0.40);
        assert!(!rt.state.peek.is_active(), "310ms leave hides peek");
    }
}

// ---- Escape precedence chain, nested sub-steps & IME preedit guards -----------------------------

#[test]
fn escape_precedence_chain_unwinds_in_exact_order() {
    // Stack overlapping states directly to prove `crate::on_key`'s exact top-to-bottom Escape priority:
    //   confirm > switcher > bar > link_preview > tab_menu > page_menu > renaming > creating_space
    //   > folder_editor > sidebar_keys > site_info > zoom_popover > nav_history > downloads_drawer
    //   > copy_hint > hover_preview > drag > tab_selection > peek > toast > private_info_open.
    let (engine, replay) = Replay::shared(vec![]);
    let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
    let active_tab = rt.state.b.current().active.unwrap();
    let other_tab = rt.state.b.current().tabs.iter().copied().find(|&t| t != active_tab).unwrap();
    let active_space = rt.state.b.active_space;
    let preview_key = lointain_engine::LINK_PREVIEW_BASE + 77;

    // Arm `sidebar_keys` first (before higher-priority overlays are stacked on top).
    {
        let mut tx = Tx::default();
        sidebar_keys::toggle(&mut rt.state, &mut tx);
        assert!(rt.state.sidebar_keys.is_on());
    }
    rt.state.confirm = Some(lointain::confirm::SpaceConfirm::Archive {
        space: active_space,
        return_focus: None,
    });
    lointain::switcher::show_for_scene(&mut rt.state, 1);
    rt.state.bar.open = true;
    rt.state.bar.mode = BarMode::NewTab;
    rt.state.link_preview = Some(lointain::link_preview::LinkPreview {
        key: preview_key,
        source_tab: Some(active_tab),
        source_space: active_space,
        private: false,
        jar: 0,
        url: "https://example.org/p".into(),
        title: "Preview".into(),
        loading: false,
        secure: true,
        failed: false,
        demo: None,
    });
    rt.state.open_tab_menu_at(active_tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], format!("tab-{}", active_tab.0), true);
    rt.state.page_menu = Some(lointain::page_menu::PageMenu {
        ctx: page_menu_at(55, active_tab.0),
        tab: active_tab,
        section: lointain::page_menu::Section::Root,
        keys: Default::default(),
        blurred: None,
    });
    rt.state.renaming = Some((active_space, rune::TextEdit::new("Personal")));
    rt.state.creating_space = Some(rune::TextEdit::new("Draft"));
    rt.state.folder_editor = Some(lointain::state::FolderEditor {
        folder: None,
        section: Section::Regular,
        initial_tabs: vec![],
        input: rune::TextEdit::new("Docs"),
        error: None,
    });
    rt.state.site_info = Some(lointain::site_info::SiteInfo {
        tab: active_tab,
        origin: "https://example.com".into(),
        url: "https://example.com".into(),
        host: "example.com".into(),
        private: false,
        secure: true,
        req: 1,
        step: lointain::site_info::Step::Overview,
        open_perm: None,
        options: Default::default(),
        permissions: None,
        cookies: None,
        storage_bytes: None,
        clearing: false,
        cleared: false,
        error: None,
        space: None,
    });
    rt.state.seed_zoom(125, true, true, true);
    rt.state.nav.entry(active_tab).or_default().back = true;
    rt.state.nav_history.open = Some(nav_history::OpenNavMenu {
        tab: active_tab,
        dir: NavDirection::Back,
        req: 1,
        anchor: [162.0, 5.0, 28.0, 28.0],
        strip: false,
        items: vec![nav_history::NavItem {
            entry_id: 1,
            url: "https://prev.example/".into(),
            title: "Prev".into(),
            host: "prev.example".into(),
            monogram: "P".into(),
        }],
        loading: false,
        keys: Default::default(),
        keyboard_driven: false,
        popover_hovered: false,
        arrow_hovered: None,
    });
    rt.state.downloads_drawer.open = true;
    rt.state.copy_hint.show_for_scene(active_tab, "https://example.com");
    rt.state.hover_preview.show_at(
        lointain::hover_preview::PreviewTarget::Tab(other_tab),
        other_tab,
        [10.0, 200.0, 200.0, 32.0],
    );
    rt.state.drag = Some(lointain::drag::Drag {
        item: lointain::drag::DragItem::Tab(active_tab),
        tab: active_tab,
        over: None,
        last: None,
        at: Some([100.0, 250.0]),
        grab: [0.0, 0.0],
    });
    rt.state.tab_selection.tabs.insert(other_tab);
    rt.state.tab_selection.space = Some(active_space);
    rt.state.notify_success("Saved");

    // Step through `crate::on_key` directly (without frame poll tearing down `sidebar_keys`)
    // so every single layer in the Escape priority stack is proven in exact order.
    let esc = |s: &mut State| {
        let mut tx = Tx::default();
        let ev = KeyEvent { key: Key::Escape, mods: Mods::default() };
        assert!(lointain::on_key(s, &ev, &mut tx), "Escape must be consumed");
    };

    // 1. confirm
    esc(&mut rt.state);
    assert!(rt.state.confirm.is_none() && rt.state.switcher.is_active(), "1: confirm first");

    // 2. switcher
    esc(&mut rt.state);
    assert!(!rt.state.switcher.is_active() && rt.state.bar.open, "2: switcher second");

    // 3. bar
    esc(&mut rt.state);
    assert!(!rt.state.bar.open && rt.state.link_preview.is_some(), "3: bar third");

    // 4. link_preview
    esc(&mut rt.state);
    assert!(rt.state.link_preview.is_none() && rt.state.tab_menu.is_some(), "4: link_preview fourth");
    assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == preview_key)));

    // 5. tab_menu (closing tab_menu also notifies hover_preview::on_menu_closed!)
    esc(&mut rt.state);
    assert!(rt.state.tab_menu.is_none() && rt.state.page_menu.is_some(), "5: tab_menu fifth");
    assert!(!rt.state.hover_preview.is_visible(), "closing tab_menu clears hover_preview via on_menu_closed");
    // Re-arm hover_preview now so steps 14 -> 15 prove copy_hint > hover_preview > drag ordering.
    rt.state.hover_preview.show_at(
        lointain::hover_preview::PreviewTarget::Tab(other_tab),
        other_tab,
        [10.0, 200.0, 200.0, 32.0],
    );

    // 6. page_menu
    esc(&mut rt.state);
    assert!(rt.state.page_menu.is_none() && rt.state.renaming.is_some(), "6: page_menu sixth");
    assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 55 })));

    // 7. renaming
    esc(&mut rt.state);
    assert!(rt.state.renaming.is_none() && rt.state.creating_space.is_some(), "7: renaming seventh");

    // 8. creating_space
    esc(&mut rt.state);
    assert!(rt.state.creating_space.is_none() && rt.state.folder_editor.is_some(), "8: creating_space eighth");

    // 9. folder_editor
    esc(&mut rt.state);
    assert!(rt.state.folder_editor.is_none() && rt.state.site_info.is_some(), "9: folder_editor ninth");

    // Note: while `site_info`/`zoom_popover`/`nav_history`/`drag`/`downloads_drawer` are active,
    // `sidebar_keys::listening()` is false (paused/overtaken), so Escape skips `sidebar_keys` until
    // those higher/pausing surfaces are cleared — proving that `sidebar_keys` does NOT steal Escape
    // from `site_info`, `zoom_popover`, or `nav_history`!

    // 10. site_info
    esc(&mut rt.state);
    assert!(rt.state.site_info.is_none() && rt.state.zoom_popover.is_some(), "10: site_info tenth");

    // 11. zoom_popover
    esc(&mut rt.state);
    assert!(rt.state.zoom_popover.is_none() && rt.state.nav_history.is_open(), "11: zoom_popover eleventh");

    // 12. nav_history
    esc(&mut rt.state);
    assert!(!rt.state.nav_history.is_open() && rt.state.downloads_drawer.open, "12: nav_history twelfth");

    // 13. downloads_drawer
    esc(&mut rt.state);
    assert!(!rt.state.downloads_drawer.open && rt.state.copy_hint.is_visible(), "13: downloads_drawer thirteenth");

    // 14. copy_hint
    esc(&mut rt.state);
    assert!(!rt.state.copy_hint.is_active() && rt.state.hover_preview.is_visible(), "14: copy_hint fourteenth");

    // 15. hover_preview
    esc(&mut rt.state);
    assert!(!rt.state.hover_preview.is_visible() && rt.state.drag.is_some(), "15: hover_preview fifteenth");

    // 16. drag
    esc(&mut rt.state);
    assert!(rt.state.drag.is_none() && rt.state.sidebar_keys.is_on(), "16: drag sixteenth (unpauses sidebar_keys!)");

    // 17. sidebar_keys (now listening again, sits ABOVE tab_selection/peek/toast!)
    assert!(sidebar_keys::listening(&rt.state), "sidebar_keys resumes listening once drag & popovers cleared");
    esc(&mut rt.state);
    assert!(!rt.state.sidebar_keys.is_on() && !rt.state.tab_selection.is_empty(), "17: sidebar_keys seventeenth");

    // 18. tab_selection
    esc(&mut rt.state);
    assert!(rt.state.tab_selection.is_empty() && rt.state.visible_toast().is_some(), "18: tab_selection eighteenth");

    // 19. peek (when sidebar hidden) sits between tab_selection and toast
    rt.state.sidebar = false;
    rt.state.sidebar_shown = 0.0;
    rt.state.peek.show_sticky();
    esc(&mut rt.state);
    assert!(!rt.state.peek.is_visible() && rt.state.visible_toast().is_some(), "19: peek nineteenth");

    // 20. toast
    esc(&mut rt.state);
    assert!(rt.state.visible_toast().is_none(), "20: toast twentieth");

    // 21. private_info_open (empty private start screen, lowest Escape priority)
    rt.state.open_private();
    rt.state.private_info_open = true;
    esc(&mut rt.state);
    assert!(!rt.state.private_info_open, "21: private_info_open twenty-first");
}

#[test]
fn escape_nested_substeps_and_ime_preedit_guards() {
    // 1. Command bar nested scope unwind: SearchQuery -> SearchPicker -> unscoped -> closed.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.enter_bar_scope(), "empty bar enters SearchPicker");
        rt.state.enter_search_query_edit(lointain_core::scope::SearchTarget::Site("Google"));
        assert!(matches!(rt.state.bar.scope, Some(lointain_core::scope::BarScope::SearchQuery { .. })));

        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.bar.scope, Some(lointain_core::scope::BarScope::SearchPicker), "1st Esc pops SearchQuery -> SearchPicker");
        assert!(rt.state.bar.open);

        press(&mut rt, Key::Escape);
        assert!(rt.state.bar.scope.is_none(), "2nd Esc pops SearchPicker -> unscoped");
        assert!(rt.state.bar.open);

        press(&mut rt, Key::Escape);
        assert!(!rt.state.bar.open, "3rd Esc closes bar");
    }

    // 2. `tab_menu` nested appearance picker & submenu unwind.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp = rt.state.b.active_space;
        rt.state.open_space_menu_at(sp, [10.0, 88.0, 200.0, 28.0], "space-name", true);
        rt.state.appearance.open = true;
        rt.frame(1.0 / 60.0);

        press(&mut rt, Key::Escape);
        assert!(!rt.state.appearance.open, "1st Esc cancels appearance picker");
        assert!(rt.state.tab_menu.is_some(), "tab_menu stays open after cancelling appearance picker");

        press(&mut rt, Key::Escape);
        assert!(rt.state.tab_menu.is_none(), "2nd Esc closes tab_menu");
    }
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.state.open_tab_menu_at(tab, TabMenuSection::MoveToSpace, [10.0, 120.0, 200.0, 28.0], format!("tab-{}", tab.0), true);
        rt.frame(1.0 / 60.0);

        press(&mut rt, Key::Escape);
        assert_eq!(
            rt.state.tab_menu.as_ref().map(|m| m.section),
            Some(TabMenuSection::Root),
            "1st Esc on tab_menu submenu pops back to Root"
        );
        press(&mut rt, Key::Escape);
        assert!(rt.state.tab_menu.is_none(), "2nd Esc closes Root tab_menu");
    }

    // 3. `page_menu` nested Zoom submenu unwinds to Root before closing & sending PageMenuCancel.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| {
            assert!(s.open_page_menu(page_menu_at(88, tab.0), tx));
            s.run_page_menu_action(lointain::page_menu::Action::OpenZoomSubmenu, tx);
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.page_menu.as_ref().map(|m| &m.section), Some(&lointain::page_menu::Section::Zoom));

        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.page_menu.as_ref().map(|m| &m.section), Some(&lointain::page_menu::Section::Root));
        assert!(!replay.borrow().sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 88 })));

        press(&mut rt, Key::Escape);
        assert!(rt.state.page_menu.is_none());
        assert!(replay.borrow().sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 88 })));
    }

    // 4. `site_info` nested permission dropdown (`open_perm`) and `Step::SiteData` unwinds before closing.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.update(|s, tx| s.toggle_site_info(tx));
        rt.state.site_info.as_mut().unwrap().open_perm = Some(SitePermission::Camera);
        rt.frame(1.0 / 60.0);

        press(&mut rt, Key::Escape);
        assert!(rt.state.site_info.as_ref().unwrap().open_perm.is_none(), "1st Esc closes permission dropdown");
        assert!(rt.state.site_info.is_some());

        rt.state.site_info.as_mut().unwrap().step = lointain::site_info::Step::SiteData;
        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.site_info.as_ref().unwrap().step, lointain::site_info::Step::Overview, "Esc on SiteData returns to Overview");
        assert!(rt.state.site_info.is_some());

        press(&mut rt, Key::Escape);
        assert!(rt.state.site_info.is_none(), "final Esc closes site_info");
    }

    // 5. IME preedit protection on `renaming`, `creating_space`, `bar`, `downloads_drawer`,
    //    `agent_pill` vs missing guard on `folder_editor`.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp = rt.state.b.active_space;
        rt.update(|s, tx| s.start_space_rename(sp, tx));
        rt.frame(1.0 / 60.0);
        rt.state.renaming.as_mut().unwrap().1.ime(&rune::Ime::Preedit("にほん".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(rt.state.renaming.is_some(), "IME preedit protects renaming from Escape");
        rt.state.renaming.as_mut().unwrap().1.cancel_composition();
        press(&mut rt, Key::Escape);
        assert!(rt.state.renaming.is_none(), "Escape cancels renaming once preedit clears");
    }
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.update(|s, tx| s.start_new_space(tx));
        rt.frame(1.0 / 60.0);
        rt.state.creating_space.as_mut().unwrap().ime(&rune::Ime::Preedit("しんき".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(rt.state.creating_space.is_some(), "IME preedit protects creating_space from Escape");
        rt.state.creating_space.as_mut().unwrap().cancel_composition();
        press(&mut rt, Key::Escape);
        assert!(rt.state.creating_space.is_none(), "Escape cancels creating_space once preedit clears");
    }
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        rt.state.bar.query.ime(&rune::Ime::Preedit("かんじ".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        // Through the real focused `bar-input`, `bar::field_key` returns false on Escape while
        // IME preedit is active so Command Bar stays open instead of closing.
        press(&mut rt, Key::Escape);
        assert!(rt.state.bar.open, "IME preedit protects Command Bar from closing on Escape");
        rt.state.bar.query.cancel_composition();
        press(&mut rt, Key::Escape);
        assert!(!rt.state.bar.open, "Escape closes bar once preedit cleared");
    }
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.update(|s, tx| s.open_downloads_drawer(tx));
        rt.frame(1.0 / 60.0);
        rt.click("downloads-search");
        rt.frame(1.0 / 60.0);
        rt.state.downloads_drawer.query.ime(&rune::Ime::Preedit("だうん".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(rt.state.downloads_drawer.open, "IME preedit protects downloads_drawer search from Escape");
        rt.state.downloads_drawer.query.cancel_composition();
        press(&mut rt, Key::Escape);
        assert!(!rt.state.downloads_drawer.open, "Escape closes downloads_drawer once preedit cleared");
    }
    {
        let mut rt = run_scene("agent-pill", STANDARD, |_| {});
        send_key(&mut rt, Key::Enter, Mods { alt: true, ..Mods::default() });
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert!(lointain::agent_pill::card_open(&rt.state));
        rt.ime(rune::Ime::Preedit("しつもん".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(lointain::agent_pill::card_open(&rt.state), "IME preedit protects agent_pill card from Escape");
        rt.ime(rune::Ime::Preedit(String::new(), None, vec![]));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert!(!lointain::agent_pill::card_open(&rt.state), "Escape shrinks agent_pill card once preedit cleared");
    }
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.update(|s, tx| s.start_folder_editor(None, Section::Regular, vec![], tx));
        rt.frame(1.0 / 60.0);
        rt.state.folder_editor.as_mut().unwrap().input.ime(&rune::Ime::Preedit("ふぉるだ".into(), None, vec![]));
        rt.frame(1.0 / 60.0);
        // While focused in Rune's text_input, Rune itself intercepts Escape during composition:
        press(&mut rt, Key::Escape);
        assert!(rt.state.folder_editor.is_some(), "focused text_input protects folder_editor during IME preedit");
        // However, unlike `renaming` and `creating_space`, window-level `crate::on_key` lacks a
        // `preedit().is_some()` check on `folder_editor`:
        rt.state.folder_editor.as_mut().unwrap().input.ime(&rune::Ime::Preedit("ふぉるだ".into(), None, vec![]));
        let mut tx = Tx::default();
        let ev = KeyEvent { key: Key::Escape, mods: Mods::default() };
        assert!(lointain::on_key(&mut rt.state, &ev, &mut tx));
        assert!(
            rt.state.folder_editor.is_none(),
            "CHARACTERIZED B3 TARGET: window-level crate::on_key lacks IME preedit guard for folder_editor"
        );
    }
}

// ---- Dismissal vs cancellation cleanup & queued_moves -------------------------------------------

#[test]
fn dismissal_vs_cancellation_cleanup_and_queued_moves() {
    // 1. `confirm`: `cancel_confirm` immediately drains `queued_moves` and restores focus,
    //    whereas `dismiss_confirm_quiet` clears confirm without touching focus or immediately
    //    draining `queued_moves` (`poll_pending_move` drains once unblocked).
    {
        let (s, r, _g) = replay_state();
        let mut rt = runtime_for(s, STANDARD);
        let sp2 = rt.state.b.spaces[1].id;
        let sp2_name = rt.state.b.space(sp2).unwrap().name.clone();
        rt.state.open_tab("https://busy.example/");
        let tab_a = rt.state.b.current().active.unwrap();
        rt.state.open_tab("https://queued.example/");
        let tab_b = rt.state.b.current().active.unwrap();
        rt.frame(1.0 / 60.0);

        rt.state.confirm = Some(lointain::confirm::SpaceConfirm::MoveBusy {
            op: lointain::jars::MoveOp::Menu(tab_a, sp2),
            title: "Busy".into(),
            why: "typing".into(),
            dst: sp2_name.clone(),
            others: 0,
        });
        rt.state.queued_moves.push_back(lointain::jars::MoveOp::Menu(tab_b, sp2));

        // Explicit cancellation (`cancel_confirm`) immediately drains `queued_moves`.
        let mut tx = Tx::default();
        assert!(rt.state.cancel_confirm(&mut tx));
        assert!(rt.state.confirm.is_none());
        assert!(rt.state.queued_moves.is_empty(), "cancel_confirm drains queued_moves immediately");
        assert!(
            rt.state.pending_move.is_some() || rt.state.b.tab(tab_b).unwrap().space == sp2,
            "queued tab_b move started or completed right away"
        );
        // If Chromium asked busy for tab_b, answer false and confirm move completes.
        if let Some(p) = rt.state.pending_move.as_ref() {
            let req = p.req;
            r.borrow_mut().deliver(Event::Busy { tab: tab_b.0, req, busy: false });
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.state.b.tab(tab_b).unwrap().space, sp2);

        // Contrast with `dismiss_confirm_quiet`: does NOT call `next_queued_move` synchronously.
        rt.state.confirm = Some(lointain::confirm::SpaceConfirm::MoveBusy {
            op: lointain::jars::MoveOp::Menu(tab_a, sp2),
            title: "Busy".into(),
            why: "typing".into(),
            dst: sp2_name,
            others: 0,
        });
        rt.state.queued_moves.push_back(lointain::jars::MoveOp::Menu(tab_a, sp2));
        let sent_before = r.borrow().sent.len();
        rt.state.dismiss_confirm_quiet();
        assert!(rt.state.confirm.is_none());
        assert_eq!(rt.state.queued_moves.len(), 1, "dismiss_confirm_quiet defers draining queued_moves to poll");
        assert!(
            !r.borrow().sent[sent_before..].iter().any(|c| matches!(c, Command::FocusPage(_) | Command::FocusUi)),
            "dismiss_confirm_quiet sends no focus command"
        );
    }

    // 2. `cancel_confirm` on `DeleteShelved { return_filter: Some(...) }` reopens shelf bar with filter.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let sp2 = rt.state.b.spaces[1].id;
        rt.state.archive_space(sp2);
        let arch_id = rt.state.b.archived[0].id;
        let item = lointain_core::shelf::ShelfId::Space(arch_id);
        let mut tx = Tx::default();
        assert!(rt.state.open_delete_shelved_popup(item, Some("wor".into()), None, &mut tx));
        assert!(rt.state.cancel_confirm(&mut tx));
        assert!(rt.state.bar.open, "cancelling shelf delete with filter reopens shelf bar");
        assert_eq!(rt.state.bar.scope, Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Shelf)));
        assert_eq!(rt.state.bar.query.text, "wor");
    }

    // 3. `page_menu`: Chromium `Event::PageContextMenuDismiss` clears menu WITHOUT sending `PageMenuCancel`.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let mut tx = Tx::default();
        assert!(rt.state.open_page_menu(page_menu_at(91, tab.0), &mut tx));
        assert!(rt.state.on_page_menu_dismissed(91, &mut tx));
        assert!(rt.state.page_menu.is_none());
        assert!(
            !replay.borrow().sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 91 })),
            "CEF-initiated PageContextMenuDismiss must not echo PageMenuCancel"
        );
    }

    // 4. `link_preview`: `dismiss_link_preview` closes ephemeral page AND focuses source tab,
    //    whereas `close_link_preview_quiet` closes ephemeral page with NO focus command.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let mut tx = Tx::default();

        rt.state.open_link_preview(Some(tab), "https://example.org/a", false, &mut tx);
        let k1 = rt.state.link_preview.as_ref().unwrap().key;
        let sent_before = replay.borrow().sent.len();
        rt.state.close_link_preview_quiet();
        {
            let r = replay.borrow();
            let after = &r.sent[sent_before..];
            assert!(after.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == k1)));
            assert!(!after.iter().any(|c| matches!(c, Command::FocusPage(_) | Command::FocusUi)));
        }

        rt.state.open_link_preview(Some(tab), "https://example.org/b", false, &mut tx);
        let k2 = rt.state.link_preview.as_ref().unwrap().key;
        let sent_before = replay.borrow().sent.len();
        assert!(rt.state.dismiss_link_preview(&mut tx));
        {
            let r = replay.borrow();
            let after = &r.sent[sent_before..];
            assert!(after.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == k2)));
            assert!(after.iter().any(|c| matches!(c, Command::FocusPage(t) if *t == tab.0)));
        }
    }

    // 5. `zoom_popover`: `revealed_peek` auto-hides peek when zoom popover closes.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| {
            s.engine = engine;
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.update(|s, tx| s.open_zoom_popover(tab, false, tx));
        assert!(rt.state.zoom_popover.as_ref().unwrap().revealed_peek);
        assert!(rt.state.peek.is_visible(), "opening zoom_popover while sidebar hidden reveals peek");
        assert!(replay.borrow().host.iter().any(|h| matches!(h, Host::ZoomPopoverOpen(true))));

        assert!(rt.state.close_zoom_popover());
        assert!(!rt.state.peek.is_visible(), "closing zoom_popover hides its revealed peek");
        assert_eq!(
            replay.borrow().host.iter().rev().find_map(|h| match h {
                Host::ZoomPopoverOpen(v) => Some(*v),
                _ => None,
            }),
            Some(false)
        );
    }

    // 6. `bar` mode transitions (`NewTab`, `Edit`, `SplitWith`, `NewSplit`, `Find`):
    //    switching away from `Find` always emits `StopFinding`, even to another bar mode.
    //    Also switching active tab while Find stays open clears highlights on the *original* `find.tab`.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let other = rt.state.b.current().tabs.iter().copied().find(|&t| t != tab).unwrap();
        for next_mode in [BarMode::NewTab, BarMode::Edit, BarMode::SplitWith, BarMode::NewSplit] {
            let mut tx = Tx::default();
            lointain::find::open(&mut rt.state, &mut tx);
            rt.state.bar.query = rune::TextEdit::new("term");
            rt.frame(1.0 / 60.0);
            let before = replay.borrow().sent.len();
            rt.state.open_bar(next_mode, &mut tx);
            assert!(rt.state.bar.open && rt.state.bar.mode == next_mode);
            assert!(
                replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::StopFinding(t) if *t == tab.0)),
                "Find -> {next_mode:?} must send StopFinding"
            );
        }

        // Active tab switch while Find is open clears highlights on `tab` (original), not `other`.
        let mut tx = Tx::default();
        lointain::find::open(&mut rt.state, &mut tx);
        rt.state.bar.query = rune::TextEdit::new("switch-needle");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.find.tab, Some(tab));
        let before = replay.borrow().sent.len();
        rt.state.select(other);
        rt.frame(1.0 / 60.0);
        assert!(
            replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::StopFinding(t) if *t == tab.0)),
            "switching tab while Find is open must StopFinding on the original tab"
        );
    }

    // 7. `pending_move` 2s timeout opens `MoveBusy` ("not answering") and `poll_pending_move`
    //    waits while `site_info` or `link_preview` is open before draining `queued_moves`.
    {
        let (mut s, _r, _g) = replay_state();
        let sp2 = s.b.spaces[1].id;
        s.open_tab("https://slow.example/");
        let slow_tab = s.b.current().active.unwrap();
        s.open_tab("https://other.example/");
        let other_tab = s.b.current().active.unwrap();
        let mut rt = runtime_for(s, STANDARD);

        // Trigger cross-space move on `slow_tab` (in a different jar -> sends AskBusy & sets pending_move).
        rt.state.move_tab_to_space_by_id(slow_tab, sp2);
        assert!(rt.state.pending_move.is_some(), "cross-jar move arms pending_move");
        rt.frame(0.05); // stamps `since`
        rt.frame(2.1); // exceeds 2s MOVE_ANSWER_SECS
        assert!(rt.state.pending_move.is_none());
        assert!(
            matches!(
                &rt.state.confirm,
                Some(lointain::confirm::SpaceConfirm::MoveBusy { why, .. }) if why == "not answering"
            ),
            "silent page after 2s timeout opens MoveBusy with 'not answering'"
        );

        // Dismiss quietly while `site_info` is open and a move is queued: `poll_pending_move` must wait.
        rt.state.dismiss_confirm_quiet();
        rt.state.queued_moves.push_back(lointain::jars::MoveOp::Menu(other_tab, sp2));
        rt.update(|s, tx| s.toggle_site_info(tx));
        assert!(rt.state.site_info.is_some());
        rt.frame(0.05);
        assert_eq!(rt.state.queued_moves.len(), 1, "poll_pending_move must wait while site_info is open");
        rt.state.close_site_info();
        rt.frame(0.05);
        assert!(rt.state.queued_moves.is_empty(), "poll_pending_move drains once site_info closes");
    }
}

// ---- Focus restoration vs quiet teardown --------------------------------------------------------

#[test]
fn focus_restoration_vs_quiet_teardown() {
    // 1. `confirm`: `return_focus` restores element key; `None` restores page focus; quiet sends neither.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let sp = rt.state.b.active_space;
        let tab = rt.state.b.current().active.unwrap();
        let mut tx = Tx::default();

        assert!(rt.state.open_archive_space_popup(sp, Some("space-name".into()), &mut tx));
        assert!(rt.state.cancel_confirm(&mut tx));
        assert_eq!(rt.state.restore_focus, Some(("space-name".into(), false)));

        rt.state.restore_focus = None;
        let before = replay.borrow().sent.len();
        assert!(rt.state.open_archive_space_popup(sp, None, &mut tx));
        assert!(rt.state.cancel_confirm(&mut tx));
        assert!(rt.state.restore_focus.is_none());
        assert!(replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusPage(t) if *t == tab.0)));
    }

    // 2. `tab_menu`: `close_tab_menu(tx, true)` restores focus with ring matching `keyboard`,
    //    `close_tab_menu(tx, false)` does not set `restore_focus`, and `dismiss_tab_menu_quiet` does neither.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let key = format!("tab-{}", tab.0);

        // Keyboard-opened menu -> Escape sets restore_focus with ring=true.
        rt.state.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], key.clone(), true);
        let mut tx = Tx::default();
        rt.state.close_tab_menu(&mut tx, true);
        assert_eq!(rt.state.restore_focus, Some((key.clone(), true)));

        // Pointer-opened menu -> restore_tab_focus=true sets restore_focus with ring=false.
        rt.state.restore_focus = None;
        rt.state.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], key.clone(), false);
        rt.state.close_tab_menu(&mut tx, true);
        assert_eq!(rt.state.restore_focus, Some((key.clone(), false)));

        // restore_tab_focus=false -> no restore_focus.
        rt.state.restore_focus = None;
        rt.state.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], key.clone(), true);
        rt.state.close_tab_menu(&mut tx, false);
        assert!(rt.state.restore_focus.is_none());

        // dismiss_tab_menu_quiet -> no restore_focus, no FocusPage.
        rt.state.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], key, true);
        rt.state.dismiss_tab_menu_quiet();
        assert!(rt.state.tab_menu.is_none());
        assert!(rt.state.restore_focus.is_none());
    }

    // 3. `sidebar_keys`: `leave` restores `FocusPage` and re-hides a temporarily revealed sidebar;
    //    `end` tears down quietly without sending `FocusPage` (and keeps sidebar visible when an
    //    inline editor or downloads drawer took over).
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| {
            s.engine = engine;
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let mut tx = Tx::default();

        sidebar_keys::toggle(&mut rt.state, &mut tx);
        assert!(rt.state.sidebar_keys.is_on() && rt.state.sidebar, "toggle reveals hidden sidebar");

        let before = replay.borrow().sent.len();
        sidebar_keys::leave(&mut rt.state, &mut tx);
        assert!(!rt.state.sidebar_keys.is_on());
        assert!(!rt.state.sidebar, "leave re-hides sidebar that only showed for sidebar_keys");
        assert!(
            replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusPage(t) if *t == tab.0)),
            "leave restores FocusPage"
        );

        // `end()` while `downloads_drawer.open == true` keeps revealed sidebar open and sends no FocusPage.
        sidebar_keys::toggle(&mut rt.state, &mut tx);
        assert!(rt.state.sidebar);
        rt.state.downloads_drawer.open = true;
        let before = replay.borrow().sent.len();
        sidebar_keys::end(&mut rt.state);
        assert!(!rt.state.sidebar_keys.is_on());
        assert!(rt.state.sidebar, "end() preserves revealed sidebar when downloads_drawer took over");
        assert!(!replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusPage(_))));
    }

    // 3b. `sidebar_keys::leave` restores `Back::Ui(key)` when toggled from a non-sidebar UI field
    //     (e.g. Settings search), instead of sending `FocusPage`.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        rt.update(|s, tx| {
            s.open_settings();
            tx.instant();
        });
        rt.frame(1.0 / 60.0);
        let focused_key = |rt: &rune::Runtime<State>| {
            rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
        };
        rt.click("settings-search");
        rt.frame(1.0 / 60.0);
        assert_eq!(focused_key(&rt).as_deref(), Some("settings-search"));

        send_key(&mut rt, Key::Command('s'), Mods { cmd: true, alt: true, ..Mods::default() });
        assert!(rt.state.sidebar_keys.is_on());
        press(&mut rt, Key::Escape);
        assert!(!rt.state.sidebar_keys.is_on());
        assert_eq!(focused_key(&rt).as_deref(), Some("settings-search"), "Escape from sidebar_keys restores Back::Ui focus");
    }

    // 4. `bar`: `close_bar` returns `FocusPage`, while `from_space_header` (`close_space_picker`)
    //    returns `FocusUi` to keep focus on the sidebar space header.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let mut tx = Tx::default();

        rt.state.open_bar(BarMode::NewTab, &mut tx);
        let before = replay.borrow().sent.len();
        rt.state.close_bar(&mut tx);
        assert!(replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusPage(t) if *t == tab.0)));

        rt.state.open_bar(BarMode::NewTab, &mut tx);
        rt.state.enter_command_scope(lointain_core::scope::CommandScope::Spaces);
        rt.state.bar.from_space_header = true;
        let before = replay.borrow().sent.len();
        press(&mut rt, Key::Escape);
        assert!(!rt.state.bar.open);
        assert!(
            replay.borrow().sent[before..].iter().any(|c| matches!(c, Command::FocusUi)),
            "Escape on space picker opened from space header returns FocusUi"
        );
    }

    // 5. `agent_pill`: `open_bar` calls `leave_keys` (drops keys, card stays open visually) and
    //    `close_bar` arms `settles` (`uncovered`), whereas Escape on card shrinks card to pill.
    {
        let mut rt = run_scene("agent-pill", STANDARD, |_| {});
        send_key(&mut rt, Key::Enter, Mods { alt: true, ..Mods::default() });
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert!(lointain::agent_pill::card_open(&rt.state));
        assert!(lointain::agent_pill::has_keys(&rt.state));

        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.bar.open);
        assert!(!lointain::agent_pill::has_keys(&rt.state), "open_bar drops agent_pill keys via leave_keys");
        assert!(lointain::agent_pill::card_open(&rt.state), "agent_pill card stays visually open behind bar");

        press(&mut rt, Key::Escape);
        assert!(!rt.state.bar.open);
        // Observable proof of `agent_pill::uncovered`: immediately clicking the pill while the
        // settle window is active does not re-open the card, whereas clicking after it settles does.
        let pill_rt_rect = rect_of(&rt, "agent-pill");
        if let Some(r) = pill_rt_rect {
            click_point(&mut rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
            assert!(!lointain::agent_pill::card_open(&rt.state), "uncovered settle guard blocks immediate stray click");
            rt.frame(0.5);
            click_point(&mut rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
            assert!(lointain::agent_pill::card_open(&rt.state), "pill click opens card once settled");
        }
    }
}

// ---- Non-modal & supporting surfaces coexistence and teardown -----------------------------------

#[test]
fn supporting_surfaces_coexistence_and_teardown() {
    // 1. `peek`: `is_held_open` intentionally coexists with sidebar-nested menus/popovers/editors/
    //    selection/reorder, and `sidebar_peek::dismiss` cascades teardown across all of them.
    {
        let mut rt = main_runtime(|s| {
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let sp = rt.state.b.active_space;
        rt.state.peek.show_sticky();
        rt.state.peek.sticky = false;

        // With `tab_menu` open inside peek, `is_held_open` stays true!
        rt.state.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], format!("tab-{}", tab.0), false);
        assert!(sidebar_peek::is_held_open(&rt.state), "tab_menu holds peek open by design");

        // Stack additional sidebar-nested surfaces inside peek and verify `sidebar_peek::dismiss` clears all.
        rt.state.tab_selection.tabs.insert(tab);
        rt.state.tab_selection.space = Some(sp);
        rt.state.folder_editor = Some(lointain::state::FolderEditor {
            folder: None,
            section: Section::Regular,
            initial_tabs: vec![],
            input: rune::TextEdit::new("X"),
            error: None,
        });
        rt.state.renaming = Some((sp, rune::TextEdit::new("Y")));
        rt.state.creating_space = Some(rune::TextEdit::new("Z"));
        rt.state.seed_zoom(125, true, true, true);
        rt.state.hover_preview.show_at(
            lointain::hover_preview::PreviewTarget::Tab(tab),
            tab,
            [10.0, 120.0, 200.0, 28.0],
        );

        let mut tx = Tx::default();
        assert!(sidebar_peek::dismiss(&mut rt.state, &mut tx));
        assert!(!rt.state.peek.is_visible());
        assert!(rt.state.tab_menu.is_none());
        assert!(rt.state.tab_selection.is_empty());
        assert!(rt.state.folder_editor.is_none());
        assert!(rt.state.renaming.is_none());
        assert!(rt.state.creating_space.is_none());
        assert!(rt.state.zoom_popover.is_none());
        assert!(!rt.state.hover_preview.is_visible());
    }

    // 2. `welcome`: closes `peek`, `appearance`, `open_menu`; blocks `sidebar_keys` and `peek::can_reveal`;
    //    Escape does NOT close `welcome`.
    {
        let mut rt = main_runtime(|s| {
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        rt.state.peek.show_sticky();
        rt.state.appearance.open = true;
        rt.state.open_menu.open("settings-dropdown");

        rt.state.open_welcome();
        assert!(rt.state.welcome.open);
        assert!(!rt.state.peek.is_visible(), "open_welcome hides peek");
        assert!(!rt.state.appearance.open, "open_welcome closes appearance picker");
        assert!(!rt.state.open_menu.is("settings-dropdown"), "open_welcome closes open_menu");
        assert!(!sidebar_peek::can_reveal(&rt.state), "welcome suppresses peek edge reveal");

        let mut tx = Tx::default();
        sidebar_keys::toggle(&mut rt.state, &mut tx);
        assert!(!rt.state.sidebar_keys.is_on(), "welcome blocks sidebar_keys::toggle");

        press(&mut rt, Key::Escape);
        assert!(rt.state.welcome.open, "Escape must not close welcome wizard");
    }

    // 3. `downloads_drawer`: closes sidebar popovers (`appearance`, `site_info`, `zoom_popover`,
    //    `nav_history`), intentionally coexists with `bar`/`toast`, and is closed by `sidebar_keys::toggle`.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.state.appearance.open = true;
        rt.state.seed_zoom(110, true, true, true);
        rt.update(|s, tx| {
            s.toggle_site_info(tx);
            s.open_downloads_drawer(tx);
        });
        assert!(rt.state.downloads_drawer.open);
        assert!(!rt.state.appearance.open);
        assert!(rt.state.site_info.is_none());
        assert!(rt.state.zoom_popover.is_none());
        assert!(!rt.state.nav_history.is_open());

        // Intentional coexistence with Command Bar and Toast.
        rt.state.notify_success("Download ready");
        send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
        assert!(rt.state.bar.open && rt.state.downloads_drawer.open && rt.state.visible_toast().is_some());
        press(&mut rt, Key::Escape);
        assert!(!rt.state.bar.open && rt.state.downloads_drawer.open);

        // `sidebar_keys::toggle` closes `downloads_drawer`.
        let mut tx = Tx::default();
        let _ = tab;
        sidebar_keys::toggle(&mut rt.state, &mut tx);
        assert!(rt.state.sidebar_keys.is_on() && !rt.state.downloads_drawer.open);
    }

    // 4. `drag` & `spaces_footer.reorder`: suppress `nav_history::open` and `peek::can_reveal`;
    //    cleared on `on_focus(false)` (window blur) and Escape.
    {
        let mut rt = main_runtime(|s| {
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        rt.state.nav.entry(tab).or_default().back = true;
        rt.state.drag = Some(lointain::drag::Drag {
            item: lointain::drag::DragItem::Tab(tab),
            tab,
            over: None,
            last: None,
            at: Some([80.0, 200.0]),
            grab: [0.0, 0.0],
        });
        assert!(!sidebar_peek::can_reveal(&rt.state), "drag suppresses peek reveal");
        let mut tx = Tx::default();
        nav_history::open(&mut rt.state, NavDirection::Back, [162.0, 5.0, 28.0, 28.0], false, false, &mut tx);
        assert!(!rt.state.nav_history.is_open(), "drag suppresses nav_history::open");

        lointain::on_focus(&mut rt.state, false, &mut tx);
        assert!(rt.state.drag.is_none(), "window blur cancels drag");

        // `spaces_footer.reorder`: suppresses peek reveal and cancels on Escape and window blur.
        let sp = rt.state.b.spaces[0].id;
        let mk_reorder = || lointain::spaces_footer::SpaceReorderDrag {
            id: sp,
            orig_index: 0,
            target_index: 1,
            start_x: 20.0,
            start_y: 820.0,
            rail_left: 10.0,
            sb_x: 0.0,
            grab_x: 10.0,
            cur_x: 52.0,
            dx: 32.0,
            dy: 0.0,
            rail_x: 42.0,
            active: true,
            invalid: false,
            edge_dir: 0,
            edge_since: f64::NAN,
            edge_repeated: false,
        };
        rt.state.spaces_footer.reorder = Some(mk_reorder());
        assert!(!sidebar_peek::can_reveal(&rt.state), "active space reorder suppresses peek reveal");
        press(&mut rt, Key::Escape);
        assert!(rt.state.spaces_footer.reorder.is_none(), "Escape cancels spaces_footer.reorder");

        rt.state.spaces_footer.reorder = Some(mk_reorder());
        lointain::on_focus(&mut rt.state, false, &mut tx);
        assert!(rt.state.spaces_footer.reorder.is_none(), "window blur cancels spaces_footer.reorder");
    }

    // 5. `tab_selection` intentionally coexists with `tab_menu` (MenuTarget::Selection).
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let tabs: Vec<_> = rt.state.b.current().tabs.iter().copied().take(2).collect();
        assert_eq!(tabs.len(), 2);
        let sp = rt.state.b.active_space;
        for &t in &tabs {
            rt.state.tab_selection.tabs.insert(t);
        }
        rt.state.tab_selection.space = Some(sp);
        let mut tx = Tx::default();
        rt.state.open_selection_menu_at(TabMenuSection::Root, [10.0, 300.0, 120.0, 28.0], "selection-move", true, &mut tx);
        assert!(rt.state.tab_menu.is_some());
        assert_eq!(rt.state.tab_selection.len(), 2, "selection stays intact while selection menu is open");
        let l = lointain::view::look(&rt.state);
        assert!(!tab_menu_entries(&rt.state, &l, rt.state.tab_menu.as_ref().unwrap()).is_empty());
    }

    // 6. `reports` card: coexists with `bar`; Escape closes unwritten card, keeps written card open.
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let mut tx = Tx::default();
        lointain::report::open_feedback(&mut rt.state, &mut tx);
        if rt.state.reports.card.is_some() {
            rt.state.open_bar(BarMode::NewTab, &mut tx);
            assert!(rt.state.reports.card.is_some(), "report draft survives opening Command Bar");
            rt.state.close_bar(&mut tx);

            // Written card stays open on Escape (only yields focus).
            rt.state.reports.card.as_mut().unwrap().note = rune::TextEdit::new("Draft bug report");
            let ev = KeyEvent { key: Key::Escape, mods: Mods::default() };
            assert!(lointain::report::on_window_key(&mut rt.state, &ev, &mut tx));
            assert!(rt.state.reports.card.is_some(), "written report card stays open on Escape");

            // Unwritten card closes on Escape.
            rt.state.reports.card.as_mut().unwrap().note = rune::TextEdit::new("");
            assert!(lointain::report::on_window_key(&mut rt.state, &ev, &mut tx));
            assert!(rt.state.reports.card.is_none(), "unwritten report card closes on Escape");
        }
    }
}

// ---- Stage 3 Depth: 91-pair summary, navigation/private teardown & deterministic sequence -------

#[test]
fn unordered_91_pairs_classification_and_asymmetry_summary() {
    // Classify all C(14, 2) = 91 unordered pairs `{a, b}` (`a < b`) from the 182 ordered
    // transitions in `expected_direct_outcome`:
    //   - CleanBothWays: neither `a -> b` nor `b -> a` overlaps.
    //   - IntentionalPauseOnly: overlaps ONLY because `sidebar_keys` pauses under a sidebar/transient
    //     surface (never accidental).
    //   - UnreachableDirectOnly: overlaps ONLY in a direction blocked by a full-window modal scrim
    //     in real UI (never reachable via user input, worth guarding in B2).
    //   - AccidentalOverlapB2: at least one direction is a genuine real-UI / shortcut / CEF-event
    //     overlap that Track B2 should eliminate.
    let mut clean_both_ways = 0usize;
    let mut intentional_pause_only = 0usize;
    let mut unreachable_direct_only = 0usize;
    let mut accidental_b2 = 0usize;
    let mut asymmetric_b2 = 0usize;

    for (i, &a) in Surface::ALL.iter().enumerate() {
        for &b in &Surface::ALL[i + 1..] {
            let ab = expected_direct_outcome(a, b);
            let ba = expected_direct_outcome(b, a);
            let overlaps = |o: Outcome| {
                matches!(
                    o,
                    Outcome::IntentionalSidebarKeysPause
                        | Outcome::UnreachableDirectOverlap
                        | Outcome::AccidentalOverlapB2
                )
            };
            if ab == Outcome::AccidentalOverlapB2 || ba == Outcome::AccidentalOverlapB2 {
                accidental_b2 += 1;
                if ab != ba {
                    asymmetric_b2 += 1;
                }
            } else if ab == Outcome::UnreachableDirectOverlap || ba == Outcome::UnreachableDirectOverlap {
                unreachable_direct_only += 1;
            } else if ab == Outcome::IntentionalSidebarKeysPause || ba == Outcome::IntentionalSidebarKeysPause {
                intentional_pause_only += 1;
            } else {
                assert!(!overlaps(ab) && !overlaps(ba));
                clean_both_ways += 1;
            }
        }
    }

    assert_eq!(
        clean_both_ways + intentional_pause_only + unreachable_direct_only + accidental_b2,
        91,
        "C(14, 2) = 91 unordered pairs"
    );
    // Exact pinned breakdown of all 91 pairs on origin/main:
    //   36 clean both ways + 6 intentional sidebar_keys pause + 16 unreachable direct-call only
    //   + 33 genuine accidental B2 pairs (27 of which are asymmetric: one direction cleans up or
    //     is scrim-blocked while the reverse forgets!).
    assert_eq!(clean_both_ways, 36);
    assert_eq!(intentional_pause_only, 6);
    assert_eq!(unreachable_direct_only, 16);
    assert_eq!(accidental_b2, 33);
    assert_eq!(asymmetric_b2, 27);

    // Characterize `open_tab_menu_at` (headless scene/test helper) vs real `open_menu_beside`:
    // `open_tab_menu_at` ONLY cancels `hover_preview` and skips cross-surface teardown!
    {
        let mut rt = main_runtime(|_| {}, STANDARD);
        let tab = rt.state.b.current().active.unwrap();
        let mut tx = Tx::default();
        rt.state.toggle_site_info(&mut tx);
        assert!(rt.state.site_info.is_some());
        rt.state.open_tab_menu_at(tab, TabMenuSection::Root, [10.0, 120.0, 200.0, 28.0], format!("tab-{}", tab.0), true);
        assert!(
            rt.state.tab_menu.is_some() && rt.state.site_info.is_some(),
            "open_tab_menu_at is a low-level scene helper and skips site_info teardown (unlike open_menu_beside)"
        );
    }
}

#[test]
fn space_tab_switch_and_private_boundary_teardown() {
    // 1. `select(other_tab)` teardown vs gaps (`folder_editor` / `confirm` / `bar` stay open).
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let active = rt.state.b.current().active.unwrap();
        let other = rt.state.b.current().tabs.iter().copied().find(|&t| t != active).unwrap();
        let sp = rt.state.b.active_space;
        let mut tx = Tx::default();

        rt.state.open_link_preview(Some(active), "https://example.org/lp", false, &mut tx);
        let lp_key = rt.state.link_preview.as_ref().unwrap().key;
        rt.state.page_menu = Some(lointain::page_menu::PageMenu {
            ctx: page_menu_at(41, active.0),
            tab: active,
            section: lointain::page_menu::Section::Root,
            keys: Default::default(),
            blurred: None,
        });
        rt.state.seed_zoom(125, true, true, true);
        rt.state.renaming = Some((sp, rune::TextEdit::new("Personal")));
        rt.state.folder_editor = Some(lointain::state::FolderEditor {
            folder: None,
            section: Section::Regular,
            initial_tabs: vec![],
            input: rune::TextEdit::new("Draft"),
            error: None,
        });

        rt.state.select(other);
        assert!(rt.state.link_preview.is_none(), "select closes link_preview");
        assert!(rt.state.page_menu.is_none(), "select dismisses page_menu");
        assert!(rt.state.zoom_popover.is_none(), "select closes zoom_popover");
        assert!(rt.state.renaming.is_none(), "select clears renaming");
        assert!(
            rt.state.folder_editor.is_some(),
            "CHARACTERIZED B2 TARGET: State::select forgets to clear folder_editor"
        );
        let r = replay.borrow();
        assert!(r.sent.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == lp_key)));
        assert!(r.sent.iter().any(|c| matches!(c, Command::PageMenuCancel { req: 41 })));
    }

    // 2. `switch_space(other_space)` clears editors & popovers, intentionally preserves `peek`,
    //    and leaves `confirm` untouched (B2 coordinator should decide explicit policy).
    {
        let mut rt = main_runtime(|s| {
            s.sidebar = false;
            s.sidebar_shown = 0.0;
        }, STANDARD);
        let sp1 = rt.state.b.spaces[0].id;
        let sp2 = rt.state.b.spaces[1].id;
        rt.state.peek.show_sticky();
        rt.state.folder_editor = Some(lointain::state::FolderEditor {
            folder: None,
            section: Section::Regular,
            initial_tabs: vec![],
            input: rune::TextEdit::new("Folder"),
            error: None,
        });
        rt.state.confirm = Some(lointain::confirm::SpaceConfirm::Archive {
            space: sp1,
            return_focus: None,
        });

        rt.state.switch_space(sp2);
        assert!(rt.state.folder_editor.is_none(), "switch_space clears folder_editor");
        assert!(rt.state.peek.is_visible(), "switch_space keeps peek visible so user can browse spaces while peeking");
        assert!(
            rt.state.confirm.is_some(),
            "CHARACTERIZED B2 TARGET: switch_space does not call dismiss_confirm_quiet()"
        );
    }

    // 3. `open_private()` vs `end_private()` boundary teardown.
    {
        let (engine, replay) = Replay::shared(vec![]);
        let mut rt = main_runtime(|s| s.engine = engine, STANDARD);
        let active = rt.state.b.current().active.unwrap();
        let mut tx = Tx::default();
        rt.state.open_link_preview(Some(active), "https://normal.example/doc", false, &mut tx);
        rt.state.open_private();
        assert!(rt.state.b.in_private());
        assert!(
            rt.state.link_preview.is_some(),
            "CHARACTERIZED B2 TARGET: open_private forgets close_link_preview_quiet()"
        );

        // Open a private tab, a private link_preview, a private Find, and a page_menu, then end_private.
        rt.state.open_tab("https://secret.example/");
        let priv_tab = rt.state.b.current().active.unwrap();
        rt.state.open_link_preview(Some(priv_tab), "https://secret.example/preview", true, &mut tx);
        let priv_lp_key = rt.state.link_preview.as_ref().unwrap().key;
        rt.state.open_bar(BarMode::Find, &mut tx);
        rt.state.bar.query = rune::TextEdit::new("secret");
        rt.state.page_menu = Some(lointain::page_menu::PageMenu {
            ctx: page_menu_at(99, priv_tab.0),
            tab: priv_tab,
            section: lointain::page_menu::Section::Root,
            keys: Default::default(),
            blurred: None,
        });

        rt.state.end_private();
        assert!(!rt.state.b.in_private());
        assert!(rt.state.link_preview.is_none(), "end_private closes private link_preview");
        assert!(!rt.state.bar.open && rt.state.bar.query.text.is_empty(), "end_private closes and wipes bar");
        assert!(rt.state.find.searched.is_empty(), "end_private wipes private find query");
        assert!(
            rt.state.page_menu.is_some(),
            "CHARACTERIZED B2 TARGET: end_private forgets dismiss_page_menu_quiet()"
        );
        assert!(
            replay.borrow().sent.iter().any(|c| matches!(c, Command::CloseTab(k) if *k == priv_lp_key)),
            "end_private closes private link_preview ephemeral page"
        );
    }
}

#[test]
fn deterministic_real_ui_surface_sequence_preserves_invariants_and_idle_redraws() {
    let (mut s, replay, _guard) = replay_state();
    s.open_tab("https://alpha.example/");
    s.open_tab("https://beta.example/");
    s.open_tab("https://gamma.example/");
    for t in s.b.current().tabs.clone() {
        if let Some(tab) = s.b.tab_mut(t) {
            tab.loading = false;
        }
        s.secure.insert(t, true);
        s.nav.entry(t).or_default().back = true;
    }
    let mut rt = runtime_for(s, STANDARD);

    let mut opened_page_menus: Vec<u64> = Vec::new();
    let mut opened_preview_keys: Vec<u64> = Vec::new();
    let mut next_req: u64 = 100;

    // Deterministic xorshift64 over 120 realistic user & Chromium events.
    let mut rng: u64 = 0xB1_50FA_CE20_2601;
    let mut next_u64 = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };

    for step in 0..120 {
        let active_tab = rt.state.b.current().active.unwrap();
        let active_space = rt.state.b.active_space;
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
            11 => {
                rt.update(|s, tx| s.toggle_site_info(tx));
                rt.frame(1.0 / 60.0);
            }
            12 => {
                send_key(&mut rt, Key::Command('='), Mods { cmd: true, ..Mods::default() });
            }
            13 => {
                rt.update(|s, tx| {
                    nav_history::open(s, NavDirection::Back, [162.0, 5.0, 28.0, 28.0], false, false, tx);
                    if let Some(req) = s.nav_history.open.as_ref().map(|m| m.req) {
                        s.on_nav_history_event(active_tab.0, req, 1, nav_entries());
                    }
                });
                rt.frame(1.0 / 60.0);
            }
            14 => {
                rt.update(|s, tx| {
                    let _ = s.open_archive_space_popup(active_space, None, tx);
                });
                rt.frame(1.0 / 60.0);
            }
            15 => {
                rt.update(|s, tx| s.press_space_name("space-name", Some([10.0, 88.0, 200.0, 28.0]), tx));
                rt.frame(1.0 / 60.0);
            }
            16 => {
                rt.update(|s, tx| s.open_downloads_drawer(tx));
                rt.frame(1.0 / 60.0);
            }
            _ => {
                rt.update(|s, tx| s.start_space_rename(active_space, tx));
                rt.frame(1.0 / 60.0);
            }
        }
        assert_state_invariants(&rt.state, &format!("deterministic sequence step {step}"));
    }

    // Unwind every Escape-dismissible surface in bounded steps.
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
    assert!(!rt.state.downloads_drawer.open);
    assert!(rt.state.renaming.is_none());
    assert!(!rt.state.sidebar_keys.is_on());

    // Every PageContextMenu opened during the sequence MUST have been cancelled exactly once.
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

    // Settled idle state MUST produce zero redraws across 10 frames (perf_gate invariant).
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    let before = redraws();
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(redraws(), before, "settled state after 120 surface transitions must have zero idle redraws");
}
