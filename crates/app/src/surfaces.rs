//! What a menu, popover, dialog or name field does to the ones already open: one table
//! ([`policy`]) for opening another, one ([`boundary_reaction`]) for leaving the tab, the Space or
//! private browsing. Each keeps its own state on [`State`]; what a lesser interaction closes
//! ([`Teardown`]) and where the keys go after a close ([`Keys`]) are said here too.

use lointain_core::{FolderId, TabId};
use rune::Tx;

use crate::state::{BarMode, State};

// ---- What closes beside a replacement, and where the keys go --------------------------------------

/// Something the person (or a page) did that closes a few surfaces, moving no keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Teardown {
    /// A tab or folder is picked up in the sidebar.
    Drag,
    /// The peeking sidebar goes away.
    PeekDismiss,
    /// A press on the window's or the peek's background.
    BackgroundPress,
    /// A Space dot is dragged to reorder.
    SpaceReorder,
    /// ⌘ or ⇧ click picks more tabs.
    SelectionClick,
    /// A press in the page gave it the keys.
    PageFocused,
    /// The page under the tab changed by itself or from its history list.
    PagePopovers,
    /// The tab on screen goes somewhere else.
    TabNavigate,
    /// Settings, Welcome or History comes up.
    NativePage,
    /// The docked sidebar is hidden.
    SidebarHide,
}

/// Where the keys go when what had them closes.
pub(crate) enum Keys {
    /// An element of the main window (with a focus ring or not): what closed was in another
    /// window, so `poll` focuses it there.
    Element(String, bool),
    /// This tab's page if it is on screen, else the active tab's, else Lointain's own UI.
    Page(Option<TabId>),
}

// ---- The surfaces and their rules ---------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    /// The command bar, but for Find.
    Bar,
    Find,
    Confirm,
    /// Also while `Ctrl+Tab` is held and nothing shows yet.
    Switcher,
    /// The sidebar's menus: a tab's, a folder's, a Space's, the selection's.
    TabMenu,
    PageMenu,
    SiteInfo,
    ZoomPopover,
    /// Also while the pointer rests on Back or Forward and the list is still to come.
    NavHistory,
    LinkPreview,
    /// The keys are in the sidebar (`⌥⌘S`).
    SidebarKeys,
    Renaming,
    CreatingSpace,
    FolderEditor,
    DownloadsDrawer,
}

use Surface::*;

impl Surface {
    pub const ALL: [Surface; 15] = [
        Bar, Find, Confirm, Switcher, TabMenu, PageMenu, SiteInfo, ZoomPopover, NavHistory, LinkPreview, SidebarKeys,
        Renaming, CreatingSpace, FolderEditor, DownloadsDrawer,
    ];

    /// In the bar's window, over the page: what the page sends late is refused under it.
    fn covers_page(self) -> bool {
        matches!(self, Bar | Find | Confirm | Switcher | TabMenu | PageMenu)
    }

    /// The sidebar's keys wait under it and come back when it closes.
    fn pauses_sidebar_keys(self) -> bool {
        matches!(self, Switcher | TabMenu | PageMenu | SiteInfo | ZoomPopover | NavHistory)
    }

    /// Hangs on the sidebar, so a peeking one stays.
    fn is_in_sidebar(self) -> bool {
        matches!(self, TabMenu | SiteInfo | ZoomPopover | NavHistory | Renaming | CreatingSpace | FolderEditor | DownloadsDrawer)
    }
}

/// Who asks for a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenOrigin {
    /// The person at Lointain's own window, or Lointain itself.
    WindowUi,
    /// A page, by an event from Chromium that can come late.
    ChromiumEvent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    TabSwitch,
    SpaceSwitch,
    OpenPrivate,
    EndPrivate,
}

/// What happens to a surface that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reaction {
    /// It stays, and the new one does not open.
    Refuse,
    /// It closes, moving no keys.
    DismissQuiet,
    /// The name in it is kept, if it is one; otherwise it closes.
    CommitOrCancelInline,
    Coexist,
}

/// What happens to `active` when `next` is asked for.
pub fn policy(active: Surface, next: Surface, origin: OpenOrigin) -> Reaction {
    use Reaction::*;
    match (active, next) {
        _ if origin == OpenOrigin::ChromiumEvent && active.covers_page() => Refuse,
        // Asked for again: its own entry toggles or refreshes it.
        _ if active == next => Coexist,
        (Confirm, _) if !next.covers_page() => Refuse,
        // A pointer resting on Back or Forward takes nothing from what is typed or read.
        (Bar | Find | LinkPreview | Renaming | CreatingSpace | FolderEditor, NavHistory) | (Bar | Find, ZoomPopover) => Refuse,
        (SidebarKeys, _) if next.pauses_sidebar_keys() => Coexist,
        // ⌘+ and ⌘- keep the preview that is read.
        (LinkPreview, ZoomPopover) => Coexist,
        (DownloadsDrawer, _) if next != SidebarKeys => Coexist,
        (Bar | Find | Switcher | PageMenu | LinkPreview, DownloadsDrawer) => Coexist,
        // A new Space's name is not kept: it would make the Space and go there.
        (Renaming | FolderEditor, _) => CommitOrCancelInline,
        _ => DismissQuiet,
    }
}

/// What happens to `surface` when `boundary` is crossed.
pub fn boundary_reaction(boundary: Boundary, surface: Surface) -> Reaction {
    use Reaction::*;
    let private = matches!(boundary, Boundary::OpenPrivate | Boundary::EndPrivate);
    match surface {
        Bar | DownloadsDrawer => Coexist,
        // Find searches the page then on screen; its words never cross into a private one or out.
        Find if !private => Coexist,
        Confirm if boundary == Boundary::TabSwitch => Coexist,
        Renaming | FolderEditor if !private => CommitOrCancelInline,
        _ => DismissQuiet,
    }
}

// ---- On the app's state -------------------------------------------------------------------------

impl State {
    pub fn is_surface_active(&self, surface: Surface) -> bool {
        match surface {
            Bar => self.bar.open && self.bar.mode != BarMode::Find,
            Find => self.bar.open && self.bar.mode == BarMode::Find,
            // Not while a move only waits to hear if its page is busy: nothing is asked yet.
            Confirm => self.confirm.is_some(),
            Switcher => self.switcher.is_active(),
            TabMenu => self.tab_menu.is_some(),
            PageMenu => self.page_menu.is_some(),
            SiteInfo => self.site_info.is_some(),
            ZoomPopover => self.zoom_popover.is_some(),
            NavHistory => self.nav_history.is_open() || self.nav_history.pending_open.is_some(),
            LinkPreview => self.link_preview.is_some(),
            SidebarKeys => self.sidebar_keys.is_on(),
            Renaming => self.renaming.is_some(),
            CreatingSpace => self.creating_space.is_some(),
            FolderEditor => self.folder_editor.is_some(),
            DownloadsDrawer => self.downloads_drawer.open,
        }
    }

    /// The same, but a pointer only resting on Back or Forward opened nothing yet.
    fn is_surface_up(&self, surface: Surface) -> bool {
        if surface == NavHistory { self.nav_history.is_open() } else { self.is_surface_active(surface) }
    }

    pub fn has_page_covering_modal(&self) -> bool {
        Surface::ALL.into_iter().any(|s| s.covers_page() && self.is_surface_active(s))
    }

    /// Whether something open keeps a peeking sidebar out.
    pub fn has_peek_holding_surface(&self) -> bool {
        Surface::ALL.into_iter().any(|s| s.is_in_sidebar() && s != DownloadsDrawer && self.is_surface_up(s))
    }

    pub fn has_sidebar_keys_pausing_surface(&self) -> bool {
        Surface::ALL.into_iter().any(|s| s.pauses_sidebar_keys() && self.is_surface_up(s))
    }

    /// Whether the next queued move waits: it may ask in a dialog, over what is open.
    pub fn blocks_queued_moves(&self) -> bool {
        self.has_page_covering_modal() || self.link_preview.is_some() || self.site_info.is_some()
    }

    /// Whether `next`, asked for now, would be refused.
    pub fn would_refuse_open(&self, next: Surface) -> bool {
        self.would_refuse_open_with_origin(next, self.surface_origin)
    }

    pub fn would_refuse_open_with_origin(&self, next: Surface, origin: OpenOrigin) -> bool {
        Surface::ALL.into_iter().any(|s| self.is_surface_active(s) && policy(s, next, origin) == Reaction::Refuse)
    }

    /// Makes room for `next`. False, with nothing touched, when something open refuses it.
    pub fn prepare_open(&mut self, next: Surface) -> bool {
        self.prepare_open_with_origin(next, self.surface_origin)
    }

    pub fn prepare_open_with_origin(&mut self, next: Surface, origin: OpenOrigin) -> bool {
        if self.would_refuse_open_with_origin(next, origin) {
            return false;
        }
        let open: Vec<(Surface, Reaction)> =
            Surface::ALL.into_iter().filter(|s| self.is_surface_active(*s)).map(|s| (s, policy(s, next, origin))).collect();
        // Names are kept before anything else closes.
        for (s, _) in open.iter().filter(|(_, r)| *r == Reaction::CommitOrCancelInline) {
            // The selection's own menu still needs the selection; a name already taken stays, with
            // its error, behind what does not stand in the sidebar too.
            let stays = next.covers_page() || matches!(next, LinkPreview | DownloadsDrawer);
            self.keep_name_quiet(*s, next == TabMenu, stays, false);
        }
        for (s, _) in open.iter().filter(|(_, r)| *r == Reaction::DismissQuiet) {
            self.dismiss_surface_quiet(*s);
        }
        let bar = matches!(next, Bar | Find);
        if bar {
            crate::agent_pill::leave_keys(self);
            self.focused_tab = None;
        }
        if !next.is_in_sidebar() {
            self.peek.hide_now();
        }
        if next == TabMenu {
            self.hover_preview.cancel_for_menu();
            self.cancel_drag();
        } else {
            self.hover_preview.dismiss_hard();
        }
        self.close_appearance_picker();
        if next.covers_page() || next == LinkPreview {
            self.open_menu.close();
        }
        if bar || next == SidebarKeys {
            self.copy_hint.dismiss();
        }
        if bar || matches!(next, SiteInfo | ZoomPopover | NavHistory) {
            self.private_info_open = false;
        }
        true
    }

    /// Closes what does not go along when `boundary` is crossed. Called before it is.
    pub fn dismiss_for_boundary(&mut self, boundary: Boundary) {
        self.link_status.clear();
        if matches!(boundary, Boundary::TabSwitch | Boundary::EndPrivate) {
            self.peek.hide_now();
        }
        if boundary != Boundary::EndPrivate {
            self.hover_preview.dismiss_hard();
        }
        for s in Surface::ALL {
            // Ending a private session in the background leaves a preview of an ordinary page.
            let ordinary = s == LinkPreview && self.link_preview.as_ref().is_some_and(|p| !p.private);
            if !self.is_surface_active(s) || (boundary == Boundary::EndPrivate && ordinary) {
                continue;
            }
            match boundary_reaction(boundary, s) {
                Reaction::CommitOrCancelInline => {
                    self.keep_name_quiet(s, false, boundary == Boundary::TabSwitch, boundary == Boundary::SpaceSwitch);
                }
                Reaction::DismissQuiet => self.dismiss_surface_quiet(s),
                Reaction::Refuse | Reaction::Coexist => {}
            }
        }
        self.close_appearance_picker();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
    }

    /// Quietly closes what `why` closes. True when something went.
    pub fn dismiss_for_teardown(&mut self, why: Teardown) -> bool {
        use Teardown as T;
        let surfaces: &[Surface] = match why {
            T::Drag => &[TabMenu, Renaming, CreatingSpace],
            T::PeekDismiss => &[TabMenu, SiteInfo, ZoomPopover, NavHistory, Renaming, CreatingSpace, FolderEditor],
            T::BackgroundPress => &[SiteInfo, ZoomPopover, NavHistory],
            T::SpaceReorder => &[TabMenu, SiteInfo, ZoomPopover, NavHistory],
            T::SelectionClick => &[TabMenu],
            T::PageFocused | T::PagePopovers => &[SiteInfo, ZoomPopover],
            T::TabNavigate => &[SiteInfo, NavHistory],
            T::NativePage => &[SiteInfo, TabMenu, Find],
            T::SidebarHide => &[SiteInfo, Renaming, CreatingSpace],
        };
        let mut closed = false;
        for &s in surfaces {
            if self.is_surface_active(s) {
                self.dismiss_surface_quiet(s);
                closed = true;
            }
        }
        if !matches!(why, T::BackgroundPress | T::PagePopovers | T::TabNavigate | T::NativePage) {
            closed |= self.hover_preview.dismiss_hard();
        }
        if !matches!(why, T::Drag | T::SelectionClick | T::PagePopovers | T::TabNavigate) {
            self.close_appearance_picker();
        }
        if matches!(why, T::SpaceReorder | T::PageFocused) {
            closed |= self.copy_hint.dismiss_clear_interaction();
        }
        if why == T::PeekDismiss {
            closed |= self.clear_tab_selection();
            closed |= self.cancel_space_reorder();
        }
        closed
    }

    /// Quietly closes the menu of folder `fid`, which is going.
    pub(crate) fn dismiss_surfaces_for_folder(&mut self, fid: FolderId) {
        if self.tab_menu.as_ref().is_some_and(|m| m.targets_folder(fid)) {
            self.dismiss_tab_menu_quiet();
        }
    }

    /// Gives the keys back after a close.
    pub(crate) fn give_keys(&mut self, to: Keys, tx: &mut Tx) {
        match to {
            Keys::Element(key, ring) => {
                self.restore_focus = Some((key.clone(), ring));
                if self.bar_inline {
                    tx.focus(key, ring);
                }
            }
            // The rule a closing link preview follows (`page_lifecycle.rs`).
            Keys::Page(tab) => self.focus_page_or_ui(tab),
        }
    }

    fn dismiss_bar_quiet(&mut self) {
        self.bar.open = false;
        crate::agent_pill::uncovered(self);
        self.bar.card_rect = None;
        crate::bar::sync_card_rect(self);
        self.bar.scope = None;
        self.colour_folder = None;
        self.bar.saved_query.clear();
        self.bar.saved_sel = 0;
        self.bar.pop_swallow_repeat = false;
        crate::suggest::clear(self);
        crate::sync_bar_overlay_no_tx(self);
    }

    fn dismiss_surface_quiet(&mut self, surface: Surface) {
        match surface {
            Bar => self.dismiss_bar_quiet(),
            Find => {
                crate::find::stop_active(self);
                self.dismiss_bar_quiet();
            }
            Confirm => self.dismiss_confirm_quiet(),
            Switcher => crate::switcher::dismiss_quiet(self),
            TabMenu => self.dismiss_tab_menu_quiet(),
            PageMenu => self.dismiss_page_menu_quiet(),
            SiteInfo => _ = self.close_site_info(),
            ZoomPopover => _ = self.close_zoom_popover(),
            NavHistory => _ = self.close_nav_history(),
            LinkPreview => self.close_link_preview_quiet(),
            SidebarKeys => crate::sidebar_keys::end(self),
            Renaming => (self.renaming, self.renaming_focused) = (None, false),
            CreatingSpace => _ = self.clear_new_space(),
            FolderEditor => self.folder_editor = None,
            DownloadsDrawer => {
                self.downloads_drawer.open = false;
                self.downloads_drawer.reset_transient();
            }
        }
    }

    fn keep_name_quiet(&mut self, surface: Surface, keep_selection: bool, keep_on_duplicate: bool, space_changed_note: bool) {
        if surface == Renaming {
            self.commit_space_rename_quiet();
        } else {
            self.commit_folder_editor_quiet(keep_selection, keep_on_duplicate, space_changed_note);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Find's words never cross the edge of private browsing, and a name being typed is kept in the
    /// Space it belongs to or not at all.
    #[test]
    fn what_stays_when_the_page_the_space_or_private_browsing_changes() {
        for b in [Boundary::TabSwitch, Boundary::SpaceSwitch, Boundary::OpenPrivate, Boundary::EndPrivate] {
            let private = matches!(b, Boundary::OpenPrivate | Boundary::EndPrivate);
            for s in Surface::ALL {
                let stays = match s {
                    Bar | DownloadsDrawer => true,
                    Find => !private,
                    Confirm => b == Boundary::TabSwitch,
                    _ => false,
                };
                let kept = matches!(s, Renaming | FolderEditor) && !private;
                let want = if stays {
                    Reaction::Coexist
                } else if kept {
                    Reaction::CommitOrCancelInline
                } else {
                    Reaction::DismissQuiet
                };
                assert_eq!(boundary_reaction(b, s), want, "{s:?}, {b:?}");
            }
        }
    }

    /// Whatever closes a name field: a rename and a folder's name are kept, and a new Space's is not,
    /// which would make the Space and go there.
    #[test]
    fn a_half_typed_name_is_kept_but_never_makes_a_space() {
        for next in Surface::ALL {
            for origin in [OpenOrigin::WindowUi, OpenOrigin::ChromiumEvent] {
                for (field, closes) in [
                    (Renaming, Reaction::CommitOrCancelInline),
                    (FolderEditor, Reaction::CommitOrCancelInline),
                    (CreatingSpace, Reaction::DismissQuiet),
                ] {
                    let want = if next == field {
                        Reaction::Coexist
                    } else if next == NavHistory {
                        Reaction::Refuse
                    } else {
                        closes
                    };
                    assert_eq!(policy(field, next, origin), want, "{field:?} under {next:?}");
                }
            }
        }
    }

    /// Not even the one that is up: a page's late ⌘L would take what is typed in the bar.
    #[test]
    fn a_page_opens_nothing_under_what_covers_it() {
        for over in [Bar, Find, Confirm, Switcher, TabMenu, PageMenu] {
            for next in Surface::ALL {
                assert_eq!(policy(over, next, OpenOrigin::ChromiumEvent), Reaction::Refuse, "{next:?} under {over:?}");
            }
        }
    }

    /// The Downloads drawer stays beside all but the sidebar's keys, whose rows it covers. Opened, it
    /// closes what hangs on the sidebar, and leaves what lies over the page.
    #[test]
    fn what_the_downloads_drawer_goes_with() {
        for s in Surface::ALL {
            let over_it = if s == SidebarKeys { Reaction::DismissQuiet } else { Reaction::Coexist };
            assert_eq!(policy(DownloadsDrawer, s, OpenOrigin::WindowUi), over_it, "{s:?} opens over it");
            let under_it = match s {
                Confirm => Reaction::Refuse,
                Bar | Find | Switcher | PageMenu | LinkPreview | DownloadsDrawer => Reaction::Coexist,
                Renaming | FolderEditor => Reaction::CommitOrCancelInline,
                TabMenu | SiteInfo | ZoomPopover | NavHistory | SidebarKeys | CreatingSpace => Reaction::DismissQuiet,
            };
            assert_eq!(policy(s, DownloadsDrawer, OpenOrigin::WindowUi), under_it, "it opens over {s:?}");
        }
    }

    /// A peeking sidebar stays for what hangs on it and goes for everything else. The drawer alone
    /// does not hold it.
    #[test]
    fn what_keeps_a_peeking_sidebar_out() {
        let over_the_page = [Bar, Find, Confirm, Switcher, PageMenu, LinkPreview, SidebarKeys];
        for s in Surface::ALL {
            assert_eq!(s.is_in_sidebar(), !over_the_page.contains(&s), "{s:?}");
        }
        for (b, stays) in
            [(Boundary::TabSwitch, false), (Boundary::SpaceSwitch, true), (Boundary::OpenPrivate, true), (Boundary::EndPrivate, false)]
        {
            let mut s = State::demo();
            (s.sidebar, s.sidebar_shown) = (false, 0.0);
            s.peek.show_sticky();
            s.dismiss_for_boundary(b);
            assert_eq!(s.peek.is_visible(), stays, "{b:?}");
        }
        let mut s = State::demo();
        s.downloads_drawer.open = true;
        assert!(!s.has_peek_holding_surface() && !s.blocks_queued_moves());
        s.downloads_drawer.open = false;
        s.creating_space = Some(rune::TextEdit::new("Draft"));
        assert!(s.has_peek_holding_surface() && !s.blocks_queued_moves());
    }

    #[test]
    fn what_only_waits_to_come_up_holds_nothing_back() {
        let mut s = State::demo();
        // A move that waits to hear if its page is busy has asked nothing yet.
        s.pending_move = Some(crate::jars::PendingMove {
            op: crate::jars::MoveOp::Menu(TabId(1), s.b.active_space),
            req: 99,
            dst: s.b.active_space,
            waiting: vec![],
            busy: vec![],
            since: Some(0.0),
        });
        assert!(!s.is_surface_active(Confirm) && !s.blocks_queued_moves());
        assert!(!s.would_refuse_open(NavHistory));

        // A pointer resting on Back: opening something else ends it, and it pins nothing.
        s.nav_history.pending_open = Some(crate::nav_history::PendingOpen {
            tab: s.b.current().active.expect("a tab on screen"),
            dir: crate::nav_history::NavDirection::Back,
            anchor: [0.0; 4],
            strip: false,
            due_at: 1.0,
        });
        assert!(s.is_surface_active(NavHistory));
        assert!(!s.has_peek_holding_surface() && !s.has_sidebar_keys_pausing_surface() && !s.blocks_queued_moves());
    }
}
