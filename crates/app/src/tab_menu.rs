//! Sidebar tab context menu: right-click or keyboard (`Shift+F10` / `ContextMenu`) on any
//! regular tab, split half, or pinned tab targets that tab by ID without switching the active page.
//!
//! Live runs draw the menu inside the shared full-window overlay (`bar_window`), so the menu
//! floats cleanly above native CEF child windows and outside clicks anywhere over the page or
//! sidebar dismiss it. Headless snapshots and tests (`s.bar_inline`) draw the identical layer
//! inline in the main window.

use std::time::Duration;

use lointain_core::{FolderId, Section as FolderSection, Side, SpaceId, TabId, TabKind};
use lointain_engine::Command;
use rune::{Color, Cursor, Cx, El, Key, KeyEvent, PointerEvent, Shadow, Spring, Transition, Tx, col, el, icon, row, spacer, text};

use crate::icons;
use crate::look::{Edges, Look, color, contact_shadow};
use crate::state::State;
use crate::view::{favicon, look, sidebar_on_right};

// ---- Sizes & menu model -------------------------------------------------------------------------

/// Compact menu card width on desktop (`221pt`, matching approved Proposal 02).
pub const MENU_W: f32 = 221.0;
/// Compact menu card width on narrow viewports (`<= 550pt`).
pub const MENU_W_NARROW: f32 = 204.0;
/// Single menu item height.
const ITEM_H: f32 = 31.0;
/// Outer padding inside the menu card.
const CARD_PAD: f32 = 6.0;
/// Vertical margin around a hairline separator (`5pt` top + `1pt` line + `5pt` bottom).
const SEP_H: f32 = 11.0;
/// Minimum margin kept between the menu card and any window edge.
const EDGE_PAD: f32 = 8.0;
/// Blur grace before closing when the overlay window loses focus (matches `bar::BLUR_GRACE`).
const BLUR_GRACE: Duration = Duration::from_millis(60);

/// What sidebar item or blank area the context menu targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuTarget {
    Tab(TabId),
    Folder(FolderId),
    /// Blank sidebar area (`Some(Kept)` / `Some(Regular)` inside a section, `None` for neutral chrome).
    Sidebar(Option<FolderSection>),
    /// A normal Space dot in the horizontal Spaces footer (current or background).
    Space(SpaceId),
    /// Multi-tab sidebar selection (`State::tab_selection`).
    Selection,
}

/// Active section of the context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Root,
    MoveToFolder,
    MoveToSpace,
    SplitWith,
    MoreAudio,
    /// A folder's colour: its space's, or one of the palette's (`#hex` is the bar's).
    FolderColour,
}

/// Live state for an open sidebar context menu (tab, folder, or blank sidebar/section).
#[derive(Clone, Debug, PartialEq)]
pub struct TabMenu {
    pub target: MenuTarget,
    /// Convenience copy of target tab when `target` is `MenuTarget::Tab(id)`.
    pub tab: TabId,
    /// Current menu page: root actions or an in-place submenu.
    pub section: Section,
    /// Highlighted item index within the current section's item list.
    pub sel: usize,
    /// Whether `sel` is actively highlighted (true on keyboard open/navigation or pointer hover).
    pub highlight: bool,
    /// Anchor rect `[x, y, w, h]` (window points) of the triggering sidebar element.
    pub anchor: [f32; 4],
    /// Element key (`"tab-N"`, `"pin-N"`, `"folder-N"`) to restore keyboard focus to on Escape.
    pub return_key: String,
    /// Whether the menu was invoked from the keyboard (`Shift+F10` / `ContextMenu`).
    pub keyboard: bool,
    /// Window blur timestamp on the app clock (seconds), settled in [`settle_focus`].
    pub blurred: Option<f64>,
    /// Last pointer position seen over menu rows so a motionless cursor never steals keyboard nav.
    pub last_pointer: Option<[f32; 2]>,
    /// Last pointer position seen anywhere in the open menu overlay (not cleared on submenu switch),
    /// used on Escape/close to distinguish a stationary cursor on the anchor tab from a pointer
    /// that moved elsewhere before closing.
    pub pointer_pos: Option<[f32; 2]>,
}

impl TabMenu {
    pub fn pointer_over_anchor(&self) -> bool {
        match self.pointer_pos {
            None => true,
            Some([x, y]) => {
                let [ax, ay, aw, ah] = self.anchor;
                x >= ax && x <= ax + aw && y >= ay && y <= ay + ah
            }
        }
    }
    pub fn targets_tab(&self, id: TabId) -> bool {
        self.target == MenuTarget::Tab(id)
    }

    pub fn targets_folder(&self, id: FolderId) -> bool {
        self.target == MenuTarget::Folder(id)
    }
}

/// Leading visual for a menu entry.
#[derive(Clone)]
pub enum Lead {
    Icon(&'static rune::Icon),
    SpaceDot(Color),
    TabFavicon(TabId),
}

/// Concrete action triggered by a menu entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Back,
    Reload,
    CopyLink,
    TogglePin,
    KeepTab,
    ReleaseTab,
    ReturnToOriginal,
    UpdateSavedUrl,
    OpenMoveToFolder,
    MoveToFolder(FolderId),
    KeepOutsideFolders,
    NewFolderWithTab(FolderSection),
    OpenMoveToSpace,
    MoveToSpace(SpaceId),
    OpenSplitWith,
    SplitWith(TabId),
    SeparateTabs,
    /// Lets the tab's page go and keeps its row (`sleep.rs`).
    PutToSleep,
    ToggleKeepAwake,
    /// Selects a sleeping tab, which loads its page again.
    WakeTab,
    /// Puts every other tab of this space that is out of view to sleep.
    SleepOtherTabs,
    /// Mutes or unmutes the target tab without switching pages.
    ToggleTabMute,
    /// Opens the secondary audio options submenu (`Mute site`, `Mute other tabs`).
    OpenMoreAudio,
    /// Mutes or unmutes the target tab's hostname for this session (isolated by privacy context).
    ToggleSiteMute,
    /// Mutes every other currently audible tab in the same privacy context.
    MuteOtherTabs,
    CloseTab,
    RemoveFromSpace,
    // Folder actions
    RenameFolder,
    NewFolder(FolderSection),
    ConvertFolder(FolderSection),
    MoveFolderToSpace(SpaceId),
    OpenAllInFolder,
    CloseAllKeepingLinks,
    CloseAllRegularInFolder,
    DissolveFolder,
    /// Opens the bar searching only this folder.
    SearchInFolder,
    /// Opens the folder colour submenu.
    OpenFolderColour,
    /// Gives the folder a palette colour (`None`: its space's).
    FolderColour(Option<usize>),
    /// Opens the bar's folder colour picker for a `#hex` of its own.
    FolderColourHex,
    DuplicateFolder,
    SplitInFolder,
    /// Lets the whole folder go to the shelf (in private browsing, closes it for good).
    LetGoFolder,
    // Space actions
    SwitchToSpace(SpaceId),
    RenameSpace(SpaceId),
    ChangeSpaceColour(SpaceId),
    /// The shelf, in the command bar.
    OpenShelf,
    ArchiveSpace(SpaceId),
    DeleteSpace(SpaceId),
    // Multi-tab selection actions
    NewFolderWithSelection,
    MoveSelectionToSpace(SpaceId),
    CloseSelection,
}

/// A single rendered row in the current section.
#[derive(Clone)]
pub struct Entry {
    pub label: String,
    pub lead: Lead,
    pub shortcut: String,
    pub submenu: bool,
    pub checked: bool,
    pub enabled: bool,
    pub danger: bool,
    pub action: Action,
    pub sep_before: bool,
}

// ---- Placement & move targets -------------------------------------------------------------------

/// Menu width for the given window width.
pub fn menu_width(win_w: f32) -> f32 {
    let base = if win_w <= 550.0 { MENU_W_NARROW } else { MENU_W };
    base.min((win_w - EDGE_PAD * 2.0).max(160.0))
}

/// Estimated total height of the menu card for `entries`, clamped to the window's usable height.
pub fn menu_height(entries: &[Entry], win_h: f32) -> f32 {
    let seps = entries.iter().filter(|e| e.sep_before).count() as f32;
    let raw = CARD_PAD * 2.0 + entries.len() as f32 * ITEM_H + seps * SEP_H;
    raw.min((win_h - EDGE_PAD * 2.0).max(120.0))
}

/// Computes `[x, y, w, h]` (window points) for the menu card anchored beside `anchor`, respecting
/// both left and right sidebar placement and clamping cleanly inside small windows (`720×480`).
pub fn card_rect(anchor: [f32; 4], on_right: bool, menu_w: f32, menu_h: f32, win_w: f32, win_h: f32) -> [f32; 4] {
    let raw_left = if on_right {
        anchor[0] - menu_w - 4.0
    } else {
        anchor[0] + anchor[2] + 4.0
    };
    let max_left = (win_w - menu_w - EDGE_PAD).max(EDGE_PAD);
    let left = raw_left.clamp(EDGE_PAD, max_left);
    let max_top = (win_h - menu_h - EDGE_PAD).max(EDGE_PAD);
    let top = (anchor[1] - CARD_PAD).clamp(EDGE_PAD, max_top);
    [left, top, menu_w, menu_h]
}

/// Eligible destination spaces for moving a tab or folder from `from_space`: other spaces on the
/// same side of the private browsing boundary.
pub fn space_move_targets(s: &State, from_space: SpaceId) -> Vec<SpaceId> {
    let is_priv = s.b.space(from_space).is_some_and(|sp| sp.private);
    s.b.spaces
        .iter()
        .filter(|sp| sp.id != from_space && sp.private == is_priv)
        .map(|sp| sp.id)
        .collect()
}

/// Eligible destination spaces for moving `tab`.
pub fn move_targets(s: &State, tab: TabId) -> Vec<SpaceId> {
    let Some(t) = s.b.tab(tab) else { return vec![] };
    space_move_targets(s, t.space)
}

/// Eligible partner tabs for splitting `tab`: all other tabs in the same space (regular tabs
/// first, then kept and pinned tabs, never crossing spaces or the private boundary).
pub fn split_targets(s: &State, tab: TabId) -> Vec<TabId> {
    let Some(t) = s.b.tab(tab) else { return vec![] };
    let Some(sp) = s.b.space(t.space) else { return vec![] };
    sp.tabs
        .iter()
        .chain(sp.folders_in(FolderSection::Regular).flat_map(|f| f.tabs.iter()))
        .chain(sp.kept.iter())
        .chain(sp.folders_in(FolderSection::Kept).flat_map(|f| f.tabs.iter()))
        .chain(sp.pinned.iter())
        .copied()
        .filter(|&other| other != tab)
        .collect()
}

/// What "Sleep other tabs" on `tab`'s menu takes: every tab of the current space that can
/// sleep (it has a page and is out of view), but the tab the menu is on.
fn sleep_other_targets(s: &State, tab: TabId) -> impl Iterator<Item = TabId> {
    crate::sleep::others(s).into_iter().filter(move |other| *other != tab)
}

// ---- Menu entries per target & stepping ---------------------------------------------------------

fn entry(label: impl Into<String>, lead: Lead, action: Action) -> Entry {
    Entry {
        label: label.into(),
        lead,
        shortcut: String::new(),
        submenu: false,
        checked: false,
        enabled: true,
        danger: false,
        action,
        sep_before: false,
    }
}

/// Builds the ordered entries for the currently open menu section, with truthful disabled states,
/// live configured shortcut hints, and private / split restrictions enforced from `State`.
pub fn entries(s: &State, l: &Look, m: &TabMenu) -> Vec<Entry> {
    match m.target {
        MenuTarget::Tab(tab_id) => tab_entries(s, l, m, tab_id),
        MenuTarget::Folder(fid) => folder_entries(s, l, m, fid),
        MenuTarget::Sidebar(sec) => sidebar_entries(s, sec),
        MenuTarget::Space(sid) => space_entries(s, sid),
        MenuTarget::Selection => selection_entries(s, l, m),
    }
}

fn selection_entries(s: &State, l: &Look, m: &TabMenu) -> Vec<Entry> {
    let ordered = s.ordered_selected_tabs();
    if ordered.is_empty() {
        return vec![];
    }
    let sp = s.b.current();
    let count = ordered.len();
    match m.section {
        Section::MoveToSpace => {
            let mut out = Vec::new();
            let opened_from_tray = m.return_key == "selection-move";
            if !opened_from_tray {
                out.push(entry("Move to Space", Lead::Icon(&icons::BACK), Action::Back));
            }
            for (idx, sp_id) in space_move_targets(s, sp.id).into_iter().enumerate() {
                let Some(dest) = s.b.space(sp_id) else { continue };
                let mut e = entry(dest.name.clone(), Lead::SpaceDot(l.space_of(dest)), Action::MoveSelectionToSpace(sp_id));
                e.sep_before = !opened_from_tray && idx == 0;
                out.push(e);
            }
            out
        }
        _ => {
            let mut out = Vec::new();
            let can_folder = crate::tab_selection::selection_folder_section(sp, &ordered).is_ok();
            let mut folder = entry("New folder with selection", Lead::Icon(&icons::FOLDER_PLUS), Action::NewFolderWithSelection);
            folder.enabled = can_folder;
            if !can_folder {
                folder.shortcut = "One tier".into();
            }
            out.push(folder);

            let can_move = !space_move_targets(s, sp.id).is_empty();
            let mut mv = entry("Move to Space", Lead::Icon(&icons::MOVE_SPACE), Action::OpenMoveToSpace);
            mv.submenu = true;
            mv.enabled = can_move;
            out.push(mv);

            let closable = crate::tab_selection::closable_count(&s.b, &ordered);
            let close_label = if count == 1 {
                "Close 1 tab".to_string()
            } else {
                format!("Close {count} tabs")
            };
            let mut close = entry(close_label, Lead::Icon(&icons::CLOSE), Action::CloseSelection);
            close.danger = true;
            close.enabled = closable > 0;
            close.sep_before = true;
            out.push(close);
            out
        }
    }
}

fn sidebar_entries(s: &State, sec: Option<FolderSection>) -> Vec<Entry> {
    match sec {
        Some(FolderSection::Kept) => vec![entry("New kept folder", Lead::Icon(&icons::FOLDER_PLUS), Action::NewFolder(FolderSection::Kept))],
        Some(FolderSection::Regular) => vec![entry("New regular folder", Lead::Icon(&icons::FOLDER_PLUS), Action::NewFolder(FolderSection::Regular))],
        None => {
            let mut out = Vec::new();
            if !s.b.in_private() {
                out.push(entry("Rename Space", Lead::Icon(&icons::PENCIL), Action::RenameSpace(s.b.active_space)));
                out.push(entry("Change colour", Lead::Icon(&icons::PALETTE), Action::ChangeSpaceColour(s.b.active_space)));
            }
            let mut kept = entry("New kept folder", Lead::Icon(&icons::BOOKMARK), Action::NewFolder(FolderSection::Kept));
            kept.sep_before = !out.is_empty();
            out.push(kept);
            out.push(entry("New regular folder", Lead::Icon(&icons::FOLDER_PLUS), Action::NewFolder(FolderSection::Regular)));
            append_space_removal_entries(s, s.b.active_space, &mut out);
            out
        }
    }
}

fn space_entries(s: &State, sid: SpaceId) -> Vec<Entry> {
    if s.b.in_private() {
        return vec![];
    }
    let Some(sp) = s.b.space(sid).filter(|sp| !sp.private) else {
        return vec![];
    };
    let mut out = Vec::new();
    if sid != s.b.active_space {
        out.push(entry(format!("Switch to {}", sp.name), Lead::Icon(&icons::CHEVRON_RIGHT), Action::SwitchToSpace(sid)));
    }
    let mut rename = entry("Rename Space", Lead::Icon(&icons::PENCIL), Action::RenameSpace(sid));
    rename.sep_before = !out.is_empty();
    out.push(rename);
    out.push(entry("Change colour", Lead::Icon(&icons::PALETTE), Action::ChangeSpaceColour(sid)));
    append_space_removal_entries(s, sid, &mut out);
    out
}

/// Letting the Space go, the shelf it goes to, and deleting it. The shelf is there for the last
/// Space too: folders are let go from it.
fn append_space_removal_entries(s: &State, sid: SpaceId, out: &mut Vec<Entry>) {
    if s.b.in_private() {
        return;
    }
    let mut shelf = entry("Shelf", Lead::Icon(&icons::ARCHIVE), Action::OpenShelf);
    if !s.b.can_archive_normal() {
        shelf.sep_before = true;
        out.push(shelf);
        return;
    }
    let mut archive = entry("Let go of Space…", Lead::Icon(&icons::ARCHIVE), Action::ArchiveSpace(sid));
    // The key acts on the Space on screen, so only that Space's menu shows it.
    if sid == s.b.active_space {
        archive.shortcut = s.keymap.hint("space.let_go");
    }
    archive.sep_before = true;
    out.push(archive);
    out.push(shelf);
    let mut delete = entry("Delete Space…", Lead::Icon(&icons::TRASH), Action::DeleteSpace(sid));
    delete.danger = true;
    out.push(delete);
}

fn folder_entries(s: &State, l: &Look, m: &TabMenu, fid: FolderId) -> Vec<Entry> {
    let sp = s.b.current();
    let Some(f) = sp.folder(fid) else { return vec![] };
    match m.section {
        Section::MoveToSpace => {
            let mut out = vec![entry("Move to Space", Lead::Icon(&icons::BACK), Action::Back)];
            for (idx, sp_id) in space_move_targets(s, sp.id).into_iter().enumerate() {
                let Some(dest) = s.b.space(sp_id) else { continue };
                let mut e = entry(dest.name.clone(), Lead::SpaceDot(l.space_of(dest)), Action::MoveFolderToSpace(sp_id));
                e.sep_before = idx == 0;
                out.push(e);
            }
            out
        }
        Section::FolderColour => {
            let mut out = vec![entry("Folder colour", Lead::Icon(&icons::BACK), Action::Back)];
            // The space's own colour, named, so it never reads as a second Grey.
            let space_colour = if sp.color.is_some() { "Space colour".to_string() } else { format!("Space colour ({})", lointain_core::theme::space_name(sp.hue)) };
            let mut same = entry(space_colour, Lead::SpaceDot(l.space_of(sp)), Action::FolderColour(None));
            same.checked = f.color.is_none();
            same.sep_before = true;
            out.push(same);
            for &i in &crate::appearance::SWATCH_ORDER {
                let c = crate::look::color(s.theme.space_color(i));
                let mut e = entry(crate::appearance::SWATCHES[i], Lead::SpaceDot(c), Action::FolderColour(Some(i)));
                e.checked = f.color == Some(lointain_core::SpaceColor::Palette(i));
                out.push(e);
            }
            let mut hex = entry("Custom #hex…", Lead::Icon(&icons::PALETTE), Action::FolderColourHex);
            hex.checked = matches!(f.color, Some(lointain_core::SpaceColor::Own(_)));
            hex.sep_before = true;
            out.push(hex);
            out
        }
        _ => {
            let reg = f.section == FolderSection::Regular;
            let has_members = !f.tabs.is_empty();
            let n = f.tabs.len();
            let open = f.tabs.iter().filter(|&&tid| s.b.tab(tid).is_some_and(|t| t.open)).count();
            let can_move = !space_move_targets(s, sp.id).is_empty();
            let count = |n: usize| format!("{n} tab{}", if n == 1 { "" } else { "s" });
            // One order for every folder: its lifetime (keep or move), then organise, then its
            // pages, then leaving it. An agent's folder offers letting go next to keeping.
            let mut out = vec![];
            // Keep is one row, checked while it holds.
            let mut keep = entry("Keep", Lead::Icon(&icons::BOOKMARK), Action::ConvertFolder(if reg { FolderSection::Kept } else { FolderSection::Regular }));
            keep.checked = !reg;
            // ⌃D and ⌃W act on the folder of the tab on screen, so only its menu shows them.
            // Letting go says how many tabs leave where it has no key to show.
            let current = s.bar_folder() == Some(fid);
            let key = |id: &str| if current { s.keymap.hint(id) } else { String::new() };
            let go_key = Some(key("folder.let_go")).filter(|k| !k.is_empty()).unwrap_or_else(|| count(n));
            keep.shortcut = key("folder.keep");
            out.push(keep);
            if let Some(owner) = &f.owner {
                let mut go = entry(if owner.done { "Let go" } else { "Stop and let go" }, Lead::Icon(&icons::ARCHIVE), Action::LetGoFolder);
                go.shortcut = go_key.clone();
                out.push(go);
            }
            let mut rename = entry("Rename folder", Lead::Icon(&icons::PENCIL), Action::RenameFolder);
            rename.sep_before = true;
            out.push(rename);
            out.push(entry("Search in this folder", Lead::Icon(&icons::SEARCH), Action::SearchInFolder));
            let mut colour = entry("Folder colour", Lead::SpaceDot(crate::look::color(f.color(sp, &s.theme))), Action::OpenFolderColour);
            colour.submenu = true;
            out.push(colour);
            let mut mv = entry("Move to Space", Lead::Icon(&icons::FOLDER_MOVE), Action::OpenMoveToSpace);
            mv.submenu = true;
            mv.enabled = can_move;
            out.push(mv);
            out.push(entry("Duplicate folder", Lead::Icon(&icons::COPY), Action::DuplicateFolder));
            out.push(entry("New folder", Lead::Icon(&icons::FOLDER_PLUS), Action::NewFolder(f.section)));

            let mut split = entry("Split two tabs", Lead::Icon(&icons::SPLIT), Action::SplitInFolder);
            split.enabled = open >= 2;
            split.sep_before = true;
            out.push(split);
            if reg {
                let mut close_all = entry("Close tabs", Lead::Icon(&icons::CLOSE), Action::CloseAllRegularInFolder);
                close_all.enabled = has_members;
                close_all.shortcut = count(n);
                out.push(close_all);
            } else {
                let mut open_all = entry("Open all tabs", Lead::Icon(&icons::STACK), Action::OpenAllInFolder);
                open_all.enabled = has_members;
                out.push(open_all);
                let mut close_keep = entry("Close tabs", Lead::Icon(&icons::MINUS), Action::CloseAllKeepingLinks);
                close_keep.enabled = open > 0;
                close_keep.shortcut = "Links stay".into();
                out.push(close_keep);
            }

            // Ungrouping loses nothing: the tabs stay, loose.
            let mut ungroup = entry("Ungroup", Lead::Icon(&icons::FOLDER), Action::DissolveFolder);
            ungroup.sep_before = true;
            out.push(ungroup);
            // An agent's folder has it beside Keep, above. Private browsing has no shelf: there a
            // folder closes for good, and says so.
            if sp.private {
                let mut go = entry("Close folder for good", Lead::Icon(&icons::TRASH), Action::LetGoFolder);
                go.danger = true;
                go.shortcut = go_key;
                out.push(go);
            } else if f.owner.is_none() {
                let mut go = entry("Let go", Lead::Icon(&icons::ARCHIVE), Action::LetGoFolder);
                go.shortcut = go_key;
                out.push(go);
            }
            out
        }
    }
}

fn tab_entries(s: &State, l: &Look, m: &TabMenu, tab_id: TabId) -> Vec<Entry> {
    let Some(tab) = s.b.tab(tab_id) else { return vec![] };
    let Some(sp) = s.b.space(tab.space) else { return vec![] };
    match m.section {
        Section::Root => {
            let kind = sp.tab_kind(tab_id).unwrap_or(TabKind::Regular);
            let pinned = kind == TabKind::Pinned;
            let preserved = matches!(kind, TabKind::Pinned | TabKind::Kept);
            let in_split = sp.split_of(tab_id).is_some();
            let can_reload = tab.open && !s.is_native_tab(tab_id);
            let can_copy = !tab.url.trim().is_empty();
            let can_move = !move_targets(s, tab_id).is_empty();
            let can_split = !split_targets(s, tab_id).is_empty();
            let reload_hint = s.keymap.hint("page.reload");
            let copy_hint = s.keymap.hint("page.copy_url");
            let pin_hint = s.keymap.hint("tab.pin");
            let unsplit_hint = s.keymap.hint("split.unsplit");
            let close_hint = s.keymap.hint("tab.close");

            let mut out = vec![];
            let mut reload = entry("Reload", Lead::Icon(&icons::RELOAD), Action::Reload);
            reload.shortcut = reload_hint;
            reload.enabled = can_reload;
            out.push(reload);

            let mut copy = entry("Copy link", Lead::Icon(&icons::LINK), Action::CopyLink);
            copy.shortcut = copy_hint;
            copy.enabled = can_copy;
            out.push(copy);

            if preserved {
                let mut ret = entry("Return to original", Lead::Icon(&icons::RETURN_ORIGIN), Action::ReturnToOriginal);
                ret.enabled = tab.is_away();
                ret.sep_before = true;
                out.push(ret);
                let mut upd = entry("Update saved URL", Lead::Icon(&icons::PENCIL), Action::UpdateSavedUrl);
                upd.enabled = tab.is_away();
                out.push(upd);
            }

            let mut pin = entry(if pinned { "Unpin tab" } else { "Pin tab" }, Lead::Icon(&icons::PIN), Action::TogglePin);
            pin.shortcut = pin_hint;
            pin.sep_before = true;
            out.push(pin);

            // Unpinning is already the way back for a pinned tab.
            if !pinned {
                let mut keep = entry("Keep", Lead::Icon(&icons::BOOKMARK), if preserved { Action::ReleaseTab } else { Action::KeepTab });
                keep.checked = preserved;
                keep.shortcut = s.keymap.hint("tab.keep");
                out.push(keep);
            }

            let mut to_folder = entry("Move to folder", Lead::Icon(&icons::FOLDER), Action::OpenMoveToFolder);
            to_folder.submenu = true;
            out.push(to_folder);

            let mut to_space = entry("Move to Space", Lead::Icon(&icons::FOLDER_MOVE), Action::OpenMoveToSpace);
            to_space.submenu = true;
            to_space.enabled = can_move;
            out.push(to_space);

            if in_split {
                let mut sep = entry("Separate tabs", Lead::Icon(&icons::SPLIT), Action::SeparateTabs);
                sep.shortcut = unsplit_hint;
                out.push(sep);
            } else {
                let mut sp_e = entry("Split with", Lead::Icon(&icons::SPLIT), Action::OpenSplitWith);
                sp_e.submenu = true;
                sp_e.enabled = can_split;
                out.push(sp_e);
            }

            // Tab & site audio controls (never for native internal tabs): keep Mute tab one click
            // away and group secondary audio controls into "More audio options".
            if !s.is_native_tab(tab_id) {
                let eff_muted = s.audio.effective_muted(s, tab_id);
                let muted_by_site = s.audio.is_muted_by_site(s, tab_id);
                let has_host = crate::audio::AudioState::tab_host(s, tab_id).is_some();
                let has_other_audible = !s.audio.other_audible_tabs(s, tab_id).is_empty();

                let mut mute_tab = entry(
                    if eff_muted { "Unmute tab" } else { "Mute tab" },
                    Lead::Icon(if eff_muted { &icons::VOLUME_HIGH } else { &icons::VOLUME_MUTED }),
                    Action::ToggleTabMute,
                );
                if muted_by_site && !s.audio.is_tab_muted(tab_id) {
                    mute_tab.shortcut = "By site".into();
                }
                mute_tab.sep_before = true;
                out.push(mute_tab);

                let mut more_audio = entry("More audio options", Lead::Icon(&icons::VOLUME_HIGH), Action::OpenMoreAudio);
                more_audio.submenu = true;
                more_audio.enabled = has_host || has_other_audible;
                out.push(more_audio);
            }

            // Sleeping tabs. The private space has none of it: its tabs never sleep. Nor is there
            // anything to offer while no Chromium runs (no tab has a page to let go).
            if !sp.private && s.engine_live {
                let mut first_of_group = true;
                if s.is_asleep(tab_id) {
                    let mut wake = entry("Wake tab", Lead::Icon(&icons::SUN), Action::WakeTab);
                    wake.sep_before = true;
                    first_of_group = false;
                    out.push(wake);
                } else if tab.open && !s.is_native_tab(tab_id) {
                    let mut sleep = entry("Put to sleep", Lead::Icon(&icons::MOON), Action::PutToSleep);
                    sleep.enabled = crate::sleep::can_sleep(s, tab_id);
                    // A tab on screen stays awake: the row says why it cannot be chosen.
                    if crate::sleep::in_view(s).contains(&Some(tab_id)) {
                        sleep.shortcut = "In view".into();
                    }
                    sleep.sep_before = true;
                    first_of_group = false;
                    out.push(sleep);
                    let kept_awake = s.sleep.is_kept_awake(tab_id);
                    let keep_label = if kept_awake { "Allow sleep" } else { "Keep awake" };
                    let keep_awake = entry(keep_label, Lead::Icon(&icons::SUN), Action::ToggleKeepAwake);
                    out.push(keep_awake);
                }
                let mut others = entry("Sleep other tabs", Lead::Icon(&icons::MOON), Action::SleepOtherTabs);
                others.enabled = sleep_other_targets(s, tab_id).next().is_some();
                others.sep_before = first_of_group;
                out.push(others);
            }

            if preserved {
                if tab.open {
                    let mut close_keep = entry("Close tab", Lead::Icon(&icons::MINUS), Action::CloseTab);
                    close_keep.shortcut = close_hint;
                    close_keep.sep_before = true;
                    out.push(close_keep);
                }
                let mut rm = entry("Remove from Space", Lead::Icon(&icons::TRASH), Action::RemoveFromSpace);
                rm.danger = true;
                rm.sep_before = !tab.open;
                out.push(rm);
            } else {
                let mut close = entry("Close tab", Lead::Icon(&icons::CLOSE), Action::CloseTab);
                close.shortcut = close_hint;
                close.sep_before = true;
                out.push(close);
            }
            out
        }
        Section::MoveToFolder => {
            let mut out = vec![entry("Move to folder", Lead::Icon(&icons::BACK), Action::Back)];
            let cur_folder = sp.folder_of(tab_id).map(|f| f.id);
            let default_sec = if sp.is_preserved(tab_id) { FolderSection::Kept } else { FolderSection::Regular };
            let mut first = true;
            for f in sp.folders_in(FolderSection::Kept).chain(sp.folders_in(FolderSection::Regular)) {
                let suffix = if f.section == FolderSection::Regular { "Tabs" } else { "Kept" };
                let mut e = entry(format!("{} · {suffix}", f.name), Lead::Icon(&icons::FOLDER), Action::MoveToFolder(f.id));
                let here = cur_folder == Some(f.id);
                e.enabled = !here;
                e.checked = here;
                e.sep_before = first;
                first = false;
                out.push(e);
            }
            let mut new_f = entry("New folder…", Lead::Icon(&icons::FOLDER_PLUS), Action::NewFolderWithTab(default_sec));
            new_f.sep_before = first;
            out.push(new_f);
            let mut loose_kept = entry("Keep outside folders", Lead::Icon(&icons::BOOKMARK), Action::KeepOutsideFolders);
            let already_loose_kept = sp.kept.contains(&tab_id);
            loose_kept.enabled = !already_loose_kept;
            loose_kept.checked = already_loose_kept;
            loose_kept.sep_before = true;
            out.push(loose_kept);
            out
        }
        Section::MoveToSpace => {
            let mut out = vec![entry("Move to Space", Lead::Icon(&icons::BACK), Action::Back)];
            for (idx, sp_id) in move_targets(s, tab_id).into_iter().enumerate() {
                let Some(dest) = s.b.space(sp_id) else { continue };
                let mut e = entry(dest.name.clone(), Lead::SpaceDot(l.space_of(dest)), Action::MoveToSpace(sp_id));
                e.sep_before = idx == 0;
                out.push(e);
            }
            out
        }
        Section::SplitWith => {
            let mut out = vec![entry("Split with", Lead::Icon(&icons::BACK), Action::Back)];
            for (idx, other_id) in split_targets(s, tab_id).into_iter().enumerate() {
                let Some(other) = s.b.tab(other_id) else { continue };
                let mut e = entry(other.label(), Lead::TabFavicon(other_id), Action::SplitWith(other_id));
                e.sep_before = idx == 0;
                out.push(e);
            }
            out
        }
        Section::FolderColour => vec![],
        Section::MoreAudio => {
            let mut out = vec![entry("More audio options", Lead::Icon(&icons::BACK), Action::Back)];
            if !s.is_native_tab(tab_id) {
                let site_muted = s.audio.is_site_muted(s, tab_id);
                let has_host = crate::audio::AudioState::tab_host(s, tab_id).is_some();
                let has_other_audible = !s.audio.other_audible_tabs(s, tab_id).is_empty();

                let mut mute_site = entry(
                    if site_muted { "Unmute site" } else { "Mute site" },
                    Lead::Icon(if site_muted { &icons::VOLUME_HIGH } else { &icons::VOLUME_MUTED }),
                    Action::ToggleSiteMute,
                );
                mute_site.enabled = has_host;
                mute_site.sep_before = true;
                out.push(mute_site);

                let mut mute_others = entry("Mute other tabs", Lead::Icon(&icons::VOLUME_MUTED), Action::MuteOtherTabs);
                mute_others.enabled = has_other_audible;
                out.push(mute_others);
            }
            out
        }
    }
}

fn first_enabled(items: &[Entry]) -> usize {
    items.iter().position(|e| e.enabled).unwrap_or(0)
}

fn step_enabled(items: &[Entry], cur: usize, highlight: bool, dir: isize) -> Option<usize> {
    let enabled: Vec<usize> = items.iter().enumerate().filter(|(_, e)| e.enabled).map(|(i, _)| i).collect();
    if enabled.is_empty() {
        return None;
    }
    if !highlight {
        return Some(if dir >= 0 { enabled[0] } else { *enabled.last().unwrap() });
    }
    let pos = enabled.iter().position(|&i| i == cur).unwrap_or(0) as isize;
    let next = (pos + dir).rem_euclid(enabled.len() as isize) as usize;
    Some(enabled[next])
}

// ---- Opening & closing menus --------------------------------------------------------------------

impl State {
    fn open_menu_common(&mut self, target: MenuTarget, tab: TabId, p: PointerEvent, return_key: String, tx: &mut Tx) {
        self.hover_preview.cancel_for_menu();
        self.close_appearance();
        self.close_site_info();
        self.renaming = None;
        self.clear_new_space();
        self.cancel_drag();
        self.dismiss_confirm_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        if self.bar.open {
            if self.bar.mode == crate::state::BarMode::Find {
                crate::find::stop_active(self);
            }
            self.bar.open = false;
            self.bar.card_rect = None;
            crate::bar::sync_card_rect(self);
            self.bar.scope = None;
            self.bar.saved_query.clear();
            self.bar.pop_swallow_repeat = false;
            crate::suggest::clear(self);
        }
        self.engine.send(Command::ClosePopover);
        let keyboard = tx.press_activation().is_none() && !p.touch();
        let anchor = crate::sidebar_peek::to_main_rect(
            self,
            [
                (p.window_x - p.x).max(0.0),
                (p.window_y - p.y).max(0.0),
                p.w.max(1.0),
                p.h.max(1.0),
            ],
        );
        let mut menu = TabMenu {
            target,
            tab,
            section: Section::Root,
            sel: 0,
            highlight: keyboard,
            anchor,
            return_key,
            keyboard,
            blurred: None,
            last_pointer: None,
            pointer_pos: None,
        };
        let l = look(self);
        let list = entries(self, &l, &menu);
        menu.sel = first_enabled(&list);
        self.tab_menu = Some(menu);
        crate::sync_bar_overlay(self, None, false, tx);
        tx.animated();
    }

    /// Opens the sidebar tab context menu targeting `id` directly without switching the active tab.
    /// When `id` belongs to an active multi-tab selection (2+ tabs), targets the whole selection.
    pub fn open_tab_menu(&mut self, id: TabId, p: PointerEvent, return_key: String, tx: &mut Tx) {
        if self.b.tab(id).is_none() {
            return;
        }
        if self.is_tab_selected(id) && self.ordered_selected_tabs().len() > 1 {
            self.open_menu_common(MenuTarget::Selection, id, p, return_key, tx);
            return;
        }
        self.open_menu_common(MenuTarget::Tab(id), id, p, return_key, tx);
    }

    /// Opens the multi-tab selection context menu directly at `anchor` (for the tray's Move button
    /// and headless scenes/tests).
    pub fn open_selection_menu_at(
        &mut self,
        section: Section,
        anchor: [f32; 4],
        return_key: impl Into<String>,
        keyboard: bool,
        tx: &mut Tx,
    ) {
        if self.ordered_selected_tabs().is_empty() {
            return;
        }
        self.hover_preview.cancel_for_menu();
        self.close_appearance();
        self.close_site_info();
        self.renaming = None;
        self.clear_new_space();
        self.cancel_drag();
        self.dismiss_confirm_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        if self.bar.open {
            if self.bar.mode == crate::state::BarMode::Find {
                crate::find::stop_active(self);
            }
            self.bar.open = false;
            self.bar.card_rect = None;
            crate::bar::sync_card_rect(self);
            self.bar.scope = None;
            self.bar.saved_query.clear();
            self.bar.pop_swallow_repeat = false;
            crate::suggest::clear(self);
        }
        let mut menu = TabMenu {
            target: MenuTarget::Selection,
            tab: TabId(0),
            section,
            sel: 0,
            highlight: keyboard,
            anchor,
            return_key: return_key.into(),
            keyboard,
            blurred: None,
            last_pointer: None,
            pointer_pos: None,
        };
        let l = look(self);
        let list = entries(self, &l, &menu);
        if list.is_empty() {
            return;
        }
        menu.sel = first_enabled(&list);
        self.tab_menu = Some(menu);
        crate::sync_bar_overlay(self, None, false, tx);
        tx.animated();
    }

    /// Opens the sidebar folder context menu targeting `fid`.
    pub fn open_folder_menu(&mut self, fid: FolderId, p: PointerEvent, return_key: String, tx: &mut Tx) {
        if self.b.current().folder(fid).is_none() {
            return;
        }
        self.open_menu_common(MenuTarget::Folder(fid), TabId(0), p, return_key, tx);
    }

    /// Opens the normal Space context menu targeting `sid` (current or background Space dot).
    pub fn open_space_menu(&mut self, sid: SpaceId, p: PointerEvent, return_key: String, tx: &mut Tx) {
        if self.b.in_private() || !self.b.space(sid).is_some_and(|sp| !sp.private) {
            return;
        }
        self.open_menu_common(MenuTarget::Space(sid), TabId(0), p, return_key, tx);
    }

    /// Opens the Space header context menu (rename, colour, folders, let go and delete) with
    /// keyboard focus return to `return_key` on Escape.
    pub fn open_space_header_menu(&mut self, p: PointerEvent, return_key: String, tx: &mut Tx) {
        self.open_menu_common(MenuTarget::Sidebar(None), TabId(0), p, return_key, tx);
    }

    /// Opens the sidebar folder context menu from its overflow `…` button.
    pub fn open_folder_menu_button(&mut self, fid: FolderId, return_key: String, tx: &mut Tx) {
        self.hover_preview.cancel_for_menu();
        self.close_appearance();
        self.close_site_info();
        self.renaming = None;
        self.clear_new_space();
        self.cancel_drag();
        self.dismiss_confirm_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        if self.bar.open {
            if self.bar.mode == crate::state::BarMode::Find {
                crate::find::stop_active(self);
            }
            self.bar.open = false;
            self.bar.card_rect = None;
            crate::bar::sync_card_rect(self);
            self.bar.scope = None;
            self.bar.saved_query.clear();
            self.bar.pop_swallow_repeat = false;
            crate::suggest::clear(self);
        }
        let anchor = crate::sidebar_peek::to_main_rect(self, [10.0, 120.0, 232.0, 34.0]);
        self.open_folder_menu_at(fid, Section::Root, anchor, return_key, false);
        if self.tab_menu.is_some() {
            crate::sync_bar_overlay(self, None, false, tx);
            tx.animated();
        }
    }

    /// Opens a blank-sidebar / section creation context menu (`New kept folder` / `New regular folder`).
    pub fn open_sidebar_menu(&mut self, section: Option<FolderSection>, p: PointerEvent, tx: &mut Tx) {
        self.hover_preview.cancel_for_menu();
        let anchor = crate::sidebar_peek::to_main_rect(self, [p.window_x.max(0.0), p.window_y.max(0.0), 1.0, 1.0]);
        self.close_appearance();
        self.close_site_info();
        self.renaming = None;
        self.clear_new_space();
        self.cancel_drag();
        self.dismiss_confirm_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        if self.bar.open {
            if self.bar.mode == crate::state::BarMode::Find {
                crate::find::stop_active(self);
            }
            self.bar.open = false;
            self.bar.card_rect = None;
            crate::bar::sync_card_rect(self);
            self.bar.scope = None;
            self.bar.saved_query.clear();
            self.bar.pop_swallow_repeat = false;
            crate::suggest::clear(self);
        }
        self.engine.send(Command::ClosePopover);
        let mut menu = TabMenu {
            target: MenuTarget::Sidebar(section),
            tab: TabId(0),
            section: Section::Root,
            sel: 0,
            highlight: false,
            anchor,
            return_key: String::new(),
            keyboard: false,
            blurred: None,
            last_pointer: None,
            pointer_pos: None,
        };
        let l = look(self);
        let list = entries(self, &l, &menu);
        menu.sel = first_enabled(&list);
        self.tab_menu = Some(menu);
        crate::sync_bar_overlay(self, None, false, tx);
        tx.animated();
    }

    /// Opens the tab context menu directly at a known anchor rect (for headless scenes and tests).
    pub fn open_tab_menu_at(&mut self, id: TabId, section: Section, anchor: [f32; 4], return_key: impl Into<String>, keyboard: bool) {
        if self.b.tab(id).is_none() {
            return;
        }
        self.hover_preview.cancel_for_menu();
        let mut menu = TabMenu {
            target: MenuTarget::Tab(id),
            tab: id,
            section,
            sel: 0,
            highlight: keyboard,
            anchor,
            return_key: return_key.into(),
            keyboard,
            blurred: None,
            last_pointer: None,
            pointer_pos: None,
        };
        let l = look(self);
        let list = entries(self, &l, &menu);
        menu.sel = if section == Section::Root {
            first_enabled(&list)
        } else if list.len() > 1 {
            1
        } else {
            0
        };
        self.tab_menu = Some(menu);
    }

    /// Opens the folder context menu directly at a known anchor rect (for headless scenes and tests).
    pub fn open_folder_menu_at(&mut self, fid: FolderId, section: Section, anchor: [f32; 4], return_key: impl Into<String>, keyboard: bool) {
        if self.b.current().folder(fid).is_none() {
            return;
        }
        self.hover_preview.cancel_for_menu();
        let mut menu = TabMenu {
            target: MenuTarget::Folder(fid),
            tab: TabId(0),
            section,
            sel: 0,
            highlight: keyboard,
            anchor,
            return_key: return_key.into(),
            keyboard,
            blurred: None,
            last_pointer: None,
            pointer_pos: None,
        };
        let l = look(self);
        let list = entries(self, &l, &menu);
        menu.sel = first_enabled(&list);
        self.tab_menu = Some(menu);
    }

    /// Opens the normal Space context menu directly at a known anchor rect (for headless scenes and tests).
    pub fn open_space_menu_at(&mut self, sid: SpaceId, anchor: [f32; 4], return_key: impl Into<String>, keyboard: bool) {
        if self.b.in_private() || !self.b.space(sid).is_some_and(|sp| !sp.private) {
            return;
        }
        self.hover_preview.cancel_for_menu();
        let mut menu = TabMenu {
            target: MenuTarget::Space(sid),
            tab: TabId(0),
            section: Section::Root,
            sel: 0,
            highlight: keyboard,
            anchor,
            return_key: return_key.into(),
            keyboard,
            blurred: None,
            last_pointer: None,
            pointer_pos: None,
        };
        let l = look(self);
        let list = entries(self, &l, &menu);
        if list.is_empty() {
            return;
        }
        menu.sel = first_enabled(&list);
        self.tab_menu = Some(menu);
    }

    /// Closes the tab context menu. When `restore_tab_focus` is true (Escape / ArrowLeft dismissal),
    /// keyboard focus returns to the triggering element in the sidebar; otherwise focus returns to
    /// the active page when closing the live overlay window.
    pub fn close_tab_menu(&mut self, tx: &mut Tx, restore_tab_focus: bool) {
        let Some(menu) = self.tab_menu.take() else { return };
        let menu_tab = (matches!(menu.target, MenuTarget::Tab(_)) && menu.pointer_over_anchor()).then_some(menu.tab);
        self.hover_preview.on_menu_closed(menu_tab, self.hovered);
        crate::sync_bar_overlay(self, None, false, tx);
        let can_restore = match menu.target {
            MenuTarget::Tab(id) => self.b.tab(id).is_some() && self.b.current().contains(id),
            MenuTarget::Folder(fid) => self.b.current().folder(fid).is_some(),
            MenuTarget::Sidebar(_) => menu.return_key == "space-name" && !self.b.in_private(),
            MenuTarget::Space(sid) => self.b.space(sid).is_some_and(|sp| !sp.private),
            MenuTarget::Selection => !self.ordered_selected_tabs().is_empty(),
        };
        if restore_tab_focus && !menu.return_key.is_empty() && can_restore {
            // The ring comes back only when the keyboard was driving (as a web menu's trigger):
            // a click outside the menu dismisses it too, and must not leave a ring on the tab row.
            let ring = menu.keyboard || tx.focus_visible();
            self.restore_focus = Some((menu.return_key.clone(), ring));
            if self.bar_inline {
                tx.focus(menu.return_key, ring);
            }
            if !self.bar_inline {
                self.engine.send(Command::FocusUi);
            }
        } else if !self.bar_inline {
            self.focus_active_target();
        }
        tx.animated();
    }

    /// Silently drops the tab menu without touching page focus (used when another navigation or
    /// state change is already taking focus).
    pub fn dismiss_tab_menu_quiet(&mut self) {
        if let Some(menu) = self.tab_menu.take() {
            let menu_tab = (matches!(menu.target, MenuTarget::Tab(_)) && menu.pointer_over_anchor()).then_some(menu.tab);
            self.hover_preview.on_menu_closed(menu_tab, self.hovered);
            crate::sync_bar_overlay_no_tx(self);
        }
    }

    fn focus_active_target(&mut self) {
        if let Some(t) = self.b.current().active
            && !self.is_native_tab(t)
        {
            self.engine.send(Command::FocusPage(t.0));
        } else {
            self.engine.send(Command::FocusUi);
        }
    }

    /// Switches between root and submenu sections in place.
    fn set_tab_menu_section(&mut self, section: Section, tx: &mut Tx) {
        let prev = self.tab_menu.as_ref().map(|m| m.section);
        let Some(mut m) = self.tab_menu.clone() else { return };
        m.section = section;
        m.last_pointer = None;
        let l = look(self);
        let list = entries(self, &l, &m);
        m.sel = match (prev, section) {
            (Some(Section::MoveToFolder), Section::Root) => list
                .iter()
                .position(|e| e.action == Action::OpenMoveToFolder && e.enabled)
                .unwrap_or_else(|| first_enabled(&list)),
            (Some(Section::MoveToSpace), Section::Root) => list
                .iter()
                .position(|e| e.action == Action::OpenMoveToSpace && e.enabled)
                .unwrap_or_else(|| first_enabled(&list)),
            (Some(Section::SplitWith), Section::Root) => list
                .iter()
                .position(|e| matches!(e.action, Action::OpenSplitWith | Action::SeparateTabs) && e.enabled)
                .unwrap_or_else(|| first_enabled(&list)),
            (Some(Section::MoreAudio), Section::Root) => list
                .iter()
                .position(|e| e.action == Action::OpenMoreAudio && e.enabled)
                .unwrap_or_else(|| first_enabled(&list)),
            (Some(Section::FolderColour), Section::Root) => list
                .iter()
                .position(|e| e.action == Action::OpenFolderColour && e.enabled)
                .unwrap_or_else(|| first_enabled(&list)),
            (_, Section::MoveToFolder | Section::MoveToSpace | Section::SplitWith | Section::MoreAudio | Section::FolderColour) => {
                list.iter().enumerate().skip(1).find(|(_, e)| e.enabled).map(|(i, _)| i).unwrap_or_else(|| first_enabled(&list))
            }
            _ => first_enabled(&list),
        };
        m.highlight = true;
        self.tab_menu = Some(m);
        tx.instant();
    }

    // ---- Running menu actions -------------------------------------------------------------------

    /// Executes a tab, folder, or blank-sidebar context menu action without switching the active
    /// page unless the action itself intentionally does so.
    pub fn run_tab_menu_action(&mut self, action: Action, tx: &mut Tx) {
        let Some(menu) = self.tab_menu.clone() else { return };
        let target = menu.tab;
        match action {
            Action::Back => {
                self.set_tab_menu_section(Section::Root, tx);
                return;
            }
            Action::OpenMoveToFolder => {
                self.set_tab_menu_section(Section::MoveToFolder, tx);
                return;
            }
            Action::OpenMoveToSpace => {
                let has_targets = match menu.target {
                    MenuTarget::Tab(id) => !move_targets(self, id).is_empty(),
                    MenuTarget::Folder(_) | MenuTarget::Selection => !space_move_targets(self, self.b.active_space).is_empty(),
                    MenuTarget::Sidebar(_) | MenuTarget::Space(_) => false,
                };
                if has_targets {
                    self.set_tab_menu_section(Section::MoveToSpace, tx);
                }
                return;
            }
            Action::OpenFolderColour => {
                if matches!(menu.target, MenuTarget::Folder(_)) {
                    self.set_tab_menu_section(Section::FolderColour, tx);
                }
                return;
            }
            Action::OpenSplitWith => {
                if !split_targets(self, target).is_empty() {
                    self.set_tab_menu_section(Section::SplitWith, tx);
                }
                return;
            }
            Action::OpenMoreAudio => {
                if !self.is_native_tab(target)
                    && (crate::audio::AudioState::tab_host(self, target).is_some()
                        || !self.audio.other_audible_tabs(self, target).is_empty())
                {
                    self.set_tab_menu_section(Section::MoreAudio, tx);
                }
                return;
            }
            _ => {}
        }

        // Action will execute: dismiss the menu first.
        self.dismiss_tab_menu_quiet();

        match action {
            Action::Reload => {
                if self.b.tab(target).is_some_and(|t| t.open) && !self.is_native_tab(target) {
                    self.toast.clear_source(lointain_core::toast::ToastSource::Tab(target.0));
                    if self.is_recovery_tab(target) {
                        self.retry_recovery(target);
                    } else {
                        self.hover_preview.on_tab_navigated(target);
                        self.failed.remove(&target);
                        if self.engine_live && !self.created.contains(&target) {
                            self.ensure_engine_tab(target);
                        } else {
                            self.engine.send(Command::Reload(target.0));
                        }
                    }
                    self.restore_menu_focus(&menu, tx);
                }
            }
            Action::CopyLink => {
                if let Some(u) = self.b.tab(target).map(|t| t.url.clone()).filter(|u| !u.trim().is_empty()) {
                    tx.copy(u);
                    self.notify_success("Link copied");
                    self.restore_menu_focus(&menu, tx);
                }
            }
            Action::TogglePin => {
                if let Some(t) = self.b.tab(target) {
                    let was_pinned = self.b.space(t.space).is_some_and(|sp| sp.pinned.contains(&target));
                    let snap = self.snapshot_undo(if was_pinned { "Tab unpinned" } else { "Tab pinned" }, Some(target));
                    let ok = if was_pinned { self.b.unpin(target).is_ok() } else { self.b.pin(target).is_ok() };
                    if ok {
                        self.dirty = true;
                        self.undo = Some(snap);
                        self.notify_undo(if was_pinned { "Tab unpinned" } else { "Tab pinned" });
                        if menu.keyboard {
                            let next_key = if was_pinned { format!("tab-{}", target.0) } else { format!("pin-{}", target.0) };
                            self.restore_focus = Some((next_key.clone(), true));
                            if self.bar_inline {
                                tx.focus(next_key, true);
                            }
                        } else if !self.bar_inline {
                            self.focus_active_target();
                        }
                    }
                }
            }
            Action::KeepTab | Action::KeepOutsideFolders => {
                self.keep_tab(target);
                self.restore_menu_focus(&menu, tx);
            }
            Action::ReleaseTab => {
                self.release_tab(target);
                self.restore_menu_focus(&menu, tx);
            }
            Action::ReturnToOriginal => {
                self.return_to_original(target);
                self.restore_menu_focus(&menu, tx);
            }
            Action::UpdateSavedUrl => {
                self.update_saved_url(target);
                self.restore_menu_focus(&menu, tx);
            }
            Action::MoveToFolder(fid) => {
                self.place_tab_in_folder(target, fid);
                self.restore_menu_focus(&menu, tx);
            }
            Action::NewFolderWithTab(sec) => {
                self.start_folder_editor(None, sec, vec![target], tx);
            }
            Action::MoveToSpace(dst) => {
                self.move_tab_to_space_by_id(target, dst);
            }
            Action::SplitWith(other) => {
                if self.b.split(target, other, Side::Right).is_ok() {
                    self.ensure_engine_tab(target);
                    self.ensure_engine_tab(other);
                    if self.is_native_tab(other) {
                        self.engine.send(Command::FocusUi);
                    } else {
                        self.engine.send(Command::FocusPage(other.0));
                    }
                    self.dirty = true;
                }
            }
            Action::SeparateTabs => {
                if self.b.unsplit(target).is_ok() {
                    self.interrupt_drag(crate::drag::DragInterrupt::SplitEnded);
                    self.dirty = true;
                    self.restore_menu_focus(&menu, tx);
                }
            }
            Action::PutToSleep => {
                // Explicit, so the page is not asked whether it is busy.
                if self.sleep_tab(target, tx.clock()) {
                    self.restore_menu_focus(&menu, tx);
                }
            }
            Action::ToggleKeepAwake => {
                let on = self.sleep.toggle_keep_awake(target);
                self.notify(if on { "Tab will stay awake this session" } else { "Tab can sleep again" });
                self.restore_menu_focus(&menu, tx);
            }
            Action::WakeTab => {
                if self.is_asleep(target) {
                    self.select(target);
                }
            }
            Action::SleepOtherTabs => {
                let clock = tx.clock();
                let others: Vec<TabId> = sleep_other_targets(self, target).collect();
                for other in others {
                    self.sleep_tab(other, clock);
                }
                self.restore_menu_focus(&menu, tx);
            }
            Action::ToggleTabMute => {
                if self.toggle_tab_mute(target) {
                    self.restore_menu_focus(&menu, tx);
                }
            }
            Action::ToggleSiteMute => {
                if self.toggle_site_mute(target) {
                    self.restore_menu_focus(&menu, tx);
                }
            }
            Action::MuteOtherTabs => {
                if self.mute_other_tabs(target) > 0 {
                    self.restore_menu_focus(&menu, tx);
                }
            }
            Action::CloseTab => {
                self.close(target);
                if !self.bar_inline {
                    self.focus_active_target();
                }
            }
            Action::RemoveFromSpace => {
                self.remove_tab(target);
                if !self.bar_inline {
                    self.focus_active_target();
                }
            }
            Action::RenameFolder => {
                if let MenuTarget::Folder(fid) = menu.target {
                    let sec = self.b.current().folder(fid).map(|f| f.section).unwrap_or(FolderSection::Kept);
                    self.start_folder_editor(Some(fid), sec, vec![], tx);
                }
            }
            Action::NewFolder(sec) => {
                self.start_folder_editor(None, sec, vec![], tx);
            }
            Action::ConvertFolder(sec) => {
                if let MenuTarget::Folder(fid) = menu.target {
                    self.convert_folder(fid, sec);
                    self.restore_menu_focus(&menu, tx);
                }
            }
            Action::MoveFolderToSpace(dst) => {
                if let MenuTarget::Folder(fid) = menu.target {
                    self.move_folder_to_space(fid, dst);
                }
            }
            Action::OpenAllInFolder => {
                if let MenuTarget::Folder(fid) = menu.target {
                    self.open_all_in_folder(fid);
                }
            }
            Action::CloseAllKeepingLinks => {
                if let MenuTarget::Folder(fid) = menu.target {
                    self.close_all_keeping_links(fid);
                }
            }
            Action::CloseAllRegularInFolder => {
                if let MenuTarget::Folder(fid) = menu.target {
                    self.close_all_regular_in_folder(fid);
                }
            }
            Action::DissolveFolder => {
                if let MenuTarget::Folder(fid) = menu.target {
                    self.dissolve_folder(fid);
                }
            }
            Action::SearchInFolder => {
                if let MenuTarget::Folder(fid) = menu.target {
                    self.open_folder_scope(fid, tx);
                    return;
                }
            }
            Action::FolderColour(hue) => {
                if let MenuTarget::Folder(fid) = menu.target {
                    self.set_folder_colour(fid, hue.map(lointain_core::SpaceColor::Palette));
                }
            }
            Action::FolderColourHex => {
                if let MenuTarget::Folder(fid) = menu.target {
                    self.open_folder_colour(fid, tx);
                    return;
                }
            }
            Action::DuplicateFolder => {
                if let MenuTarget::Folder(fid) = menu.target {
                    self.duplicate_folder(fid);
                }
            }
            Action::SplitInFolder => {
                if let MenuTarget::Folder(fid) = menu.target {
                    self.split_in_folder(fid);
                }
            }
            Action::LetGoFolder => {
                if let MenuTarget::Folder(fid) = menu.target {
                    self.let_go_folder(fid);
                }
            }
            Action::SwitchToSpace(sid) => {
                if self.b.space(sid).is_some_and(|sp| !sp.private) {
                    self.switch_space(sid);
                }
            }
            Action::RenameSpace(sid) => {
                if !self.b.in_private() && self.b.space(sid).is_some_and(|sp| !sp.private) {
                    if sid == self.b.active_space {
                        self.start_space_rename(sid, tx);
                    } else {
                        self.open_rename_space_bar(sid, tx);
                    }
                }
            }
            Action::ChangeSpaceColour(sid) => {
                self.open_appearance_for(sid, tx);
            }
            Action::ArchiveSpace(sid) => {
                self.open_archive_space_popup(sid, None, tx);
            }
            Action::OpenShelf => self.open_shelf(tx),
            Action::DeleteSpace(sid) => {
                self.open_delete_space_popup(sid, None, tx);
            }
            Action::NewFolderWithSelection => {
                self.start_folder_from_selection(tx);
            }
            Action::MoveSelectionToSpace(dst) => {
                self.move_selected_tabs_to_space(dst);
            }
            Action::CloseSelection => {
                self.close_selected_tabs();
            }
            Action::Back | Action::OpenMoveToFolder | Action::OpenMoveToSpace | Action::OpenSplitWith | Action::OpenMoreAudio | Action::OpenFolderColour => {}
        }
        tx.animated();
    }

    fn restore_menu_focus(&mut self, menu: &TabMenu, tx: &mut Tx) {
        if menu.keyboard && !menu.return_key.is_empty() {
            let valid = match menu.target {
                MenuTarget::Tab(id) => self.b.current().contains(id),
                MenuTarget::Folder(fid) => self.b.current().folder(fid).is_some(),
                MenuTarget::Sidebar(_) => menu.return_key == "space-name" && !self.b.in_private(),
                MenuTarget::Space(sid) => self.b.space(sid).is_some_and(|sp| !sp.private),
                MenuTarget::Selection => !self.ordered_selected_tabs().is_empty(),
            };
            if valid {
                self.restore_focus = Some((menu.return_key.clone(), true));
                if self.bar_inline {
                    tx.focus(menu.return_key.clone(), true);
                }
                return;
            }
        }
        if !self.bar_inline {
            self.focus_active_target();
        }
    }

    /// Moves `tab` into `dst` (retaining pinned/kept/regular type, never auto-keeping, with Undo),
    /// leaving the active page intact when moving an inactive tab and respecting Settings tabs.
    pub fn move_tab_to_space_by_id(&mut self, tab: TabId, dst: SpaceId) {
        let Some(from) = self.b.tab(tab).map(|t| t.space) else { return };
        if from == dst {
            return;
        }
        if self.hold_move(crate::jars::MoveOp::Menu(tab, dst), &[tab], dst) {
            return;
        }
        let Some(dest_sp) = self.b.space(dst) else { return };
        let dest_name = dest_sp.name.clone();
        let was_active_here = self.b.current().active == Some(tab);
        let had_page = self.b.current().active.is_some();
        let note = self.moved_note(format!("Moved to {dest_name}"), dst, self.created.contains(&tab));
        let snap = self.snapshot_undo(note.clone(), Some(tab));
        if self.b.move_tab_to_space(tab, dst).is_err() {
            return;
        }
        // Its page lived in the old space's cookie jar: it opens again in this one's.
        self.rehome_pages();
        self.dirty = true;
        self.landed = Some(tab);
        self.undo = Some(snap);
        self.notify_undo(note);
        if was_active_here {
            match self.b.current().active {
                Some(a) if self.is_native_tab(a) => self.engine.send(Command::FocusUi),
                Some(a) => {
                    self.ensure_engine_tab(a);
                    self.engine.send(Command::FocusPage(a.0));
                }
                None if had_page => self.engine.send(Command::FocusUi),
                None => {}
            }
        } else if !self.bar_inline {
            self.focus_active_target();
        }
    }
}

// ---- Keys & focus -------------------------------------------------------------------------------

/// Handles keyboard navigation inside an open tab context menu.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(menu) = s.tab_menu.clone() else { return false };
    let l = look(s);
    let list = entries(s, &l, &menu);
    let plain = !ev.mods.cmd && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.shift;

    let has_back = menu.section != Section::Root
        && !(menu.target == MenuTarget::Selection && menu.return_key == "selection-move");

    match ev.key {
        Key::Escape => {
            if has_back {
                s.set_tab_menu_section(Section::Root, tx);
            } else {
                s.close_tab_menu(tx, true);
            }
            true
        }
        Key::Left if plain => {
            if has_back {
                s.set_tab_menu_section(Section::Root, tx);
            } else {
                s.close_tab_menu(tx, true);
            }
            true
        }
        Key::Right if plain => {
            if menu.highlight
                && let Some(item) = list.get(menu.sel)
                && item.enabled
                && item.submenu
            {
                s.run_tab_menu_action(item.action, tx);
            }
            true
        }
        Key::Down => {
            if let Some(next) = step_enabled(&list, menu.sel, menu.highlight, 1)
                && let Some(m) = &mut s.tab_menu
            {
                m.sel = next;
                m.highlight = true;
                tx.scroll_into_view(format!("tab-menu-item-{next}"));
                tx.instant();
            }
            true
        }
        Key::Up => {
            if let Some(next) = step_enabled(&list, menu.sel, menu.highlight, -1)
                && let Some(m) = &mut s.tab_menu
            {
                m.sel = next;
                m.highlight = true;
                tx.scroll_into_view(format!("tab-menu-item-{next}"));
                tx.instant();
            }
            true
        }
        Key::Home => {
            let next = first_enabled(&list);
            if let Some(m) = &mut s.tab_menu {
                m.sel = next;
                m.highlight = true;
                tx.scroll_into_view(format!("tab-menu-item-{next}"));
                tx.instant();
            }
            true
        }
        Key::End => {
            if let Some(last) = list.iter().rposition(|e| e.enabled)
                && let Some(m) = &mut s.tab_menu
            {
                m.sel = last;
                m.highlight = true;
                tx.scroll_into_view(format!("tab-menu-item-{last}"));
                tx.instant();
            }
            true
        }
        Key::Tab => {
            let dir = if ev.mods.shift { -1 } else { 1 };
            if let Some(next) = step_enabled(&list, menu.sel, menu.highlight, dir)
                && let Some(m) = &mut s.tab_menu
            {
                m.sel = next;
                m.highlight = true;
                tx.scroll_into_view(format!("tab-menu-item-{next}"));
                tx.instant();
            }
            true
        }
        Key::Enter => {
            if let Some(item) = list.get(menu.sel)
                && item.enabled
            {
                s.run_tab_menu_action(item.action, tx);
            }
            true
        }
        Key::Text(ref t) if t == " " && plain => {
            if let Some(item) = list.get(menu.sel)
                && item.enabled
            {
                s.run_tab_menu_action(item.action, tx);
            }
            true
        }
        _ => true,
    }
}

/// Overlay window focus changes while the tab menu is open.
pub fn on_focus(s: &mut State, focused: bool, tx: &mut Tx) {
    let Some(m) = &mut s.tab_menu else { return };
    if focused {
        m.blurred = None;
    } else {
        m.blurred = Some(f64::NAN);
        tx.wake_after(BLUR_GRACE);
    }
}

/// Settles focus after a brief grace period (matching `bar::settle_focus`): re-focuses if Lointain
/// is still active (background Chromium load stole key), or closes if the user switched apps.
/// Also closes stale menus whose target tab disappeared or left the active space.
pub fn settle_focus(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let Some(menu) = &s.tab_menu else { return false };
    let target_valid = match menu.target {
        MenuTarget::Tab(id) => s.b.current().contains(id),
        MenuTarget::Folder(fid) => s.b.current().folder(fid).is_some(),
        MenuTarget::Sidebar(_) => true,
        MenuTarget::Space(sid) => !s.b.in_private() && s.b.space(sid).is_some_and(|sp| !sp.private),
        MenuTarget::Selection => !s.ordered_selected_tabs().is_empty(),
    };
    if !target_valid || (!s.sidebar && !s.peek.is_visible()) {
        s.close_tab_menu(tx, false);
        return true;
    }
    let Some(at) = menu.blurred else { return false };
    if at.is_nan() {
        if let Some(m) = &mut s.tab_menu {
            m.blurred = Some(clock);
        }
        tx.wake_after(BLUR_GRACE);
        return false;
    }
    let waited = clock - at;
    if waited < BLUR_GRACE.as_secs_f64() {
        tx.wake_after(BLUR_GRACE - Duration::from_secs_f64(waited.max(0.0)));
        return false;
    }
    if let Some(m) = &mut s.tab_menu {
        m.blurred = None;
    }
    if s.engine.app_active() {
        crate::sync_bar_overlay(s, Some(clock), true, tx);
    } else {
        s.close_tab_menu(tx, false);
    }
    true
}

// ---- Palette & view -----------------------------------------------------------------------------

/// Menu surface tokens for Air light and Private Night / dark themes.
struct Palette {
    bg: Color,
    border: Color,
    rim: Color,
    sep: Color,
    ink: Color,
    icon: Color,
    muted: Color,
    hover_bg: Color,
    danger_ink: Color,
    danger_bg: Color,
    shadow_far: (f32, f32, Color),
    shadow_near: Shadow,
}

fn palette(l: &Look, blur: bool) -> Palette {
    if l.dark {
        Palette {
            bg: if blur { color("#201D2C").alpha(0.96) } else { color("#201D2C") },
            border: l.bar_border_or(Color::WHITE.alpha(0.09)),
            rim: l.ink.alpha(0.06),
            sep: Color::WHITE.alpha(0.09),
            ink: color("#EFECFA"),
            icon: color("#BDB7D3"),
            muted: color("#BDB7D3"),
            hover_bg: color("#383248"),
            danger_ink: color("#FFAFA6"),
            danger_bg: color("#482C38"),
            shadow_far: (10.0, 28.0, Color::BLACK.alpha(0.52)),
            shadow_near: contact_shadow(6.0, Color::BLACK.alpha(0.30)),
        }
    } else {
        Palette {
            bg: if blur { color("#FEFEFE").alpha(0.97) } else { color("#FEFEFE") },
            border: Color::BLACK.alpha(0.09),
            rim: Color::WHITE.alpha(if blur { 0.65 } else { 0.45 }),
            sep: Color::BLACK.alpha(0.09),
            ink: color("#212123"),
            icon: color("#606168"),
            muted: color("#606168"),
            hover_bg: color("#171717").alpha(0.065),
            danger_ink: color("#AC3528"),
            danger_bg: color("#FCECE8"),
            shadow_far: (7.0, 25.0, Color::BLACK.alpha(0.12)),
            shadow_near: contact_shadow(5.0, Color::BLACK.alpha(0.07)),
        }
    }
}

/// Renders the tab context menu inside the full-window overlay (live) or inline layer (headless).
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let l = look(s);
    cx.focus_ring(2.0, 2.0, l.accent);
    let root = el().w_full().h_full().key("tab-menu-root");
    let Some(menu) = &s.tab_menu else {
        return root;
    };
    let menu_label = match menu.target {
        MenuTarget::Tab(id) => match s.b.tab(id) {
            Some(t) => t.label(),
            None => return root,
        },
        MenuTarget::Folder(fid) => match s.b.current().folder(fid) {
            Some(f) => f.name.clone(),
            None => return root,
        },
        MenuTarget::Sidebar(_) => s.b.current().name.clone(),
        MenuTarget::Space(sid) => match s.b.space(sid) {
            Some(sp) => sp.name.clone(),
            None => return root,
        },
        MenuTarget::Selection => {
            let n = s.ordered_selected_tabs().len();
            if n == 0 {
                return root;
            }
            format!("{n} selected tabs")
        }
    };
    let list = entries(s, &l, menu);
    if list.is_empty() {
        return root;
    }

    let (win_w, win_h) = cx.window_size();
    let reduced_transparency = cx.system_reduced_transparency();
    let reduced_motion = cx.system_reduced_motion();
    let blur = s.theme.effects.bar_blur && !reduced_transparency;
    let pal = palette(&l, blur);

    let w = if menu.target == MenuTarget::Selection {
        226.0_f32.min((win_w - EDGE_PAD * 2.0).max(160.0))
    } else {
        menu_width(win_w)
    };
    let h = menu_height(&list, win_h);
    let [left, top, _, _] = card_rect(menu.anchor, sidebar_on_right(s), w, h, win_w, win_h);

    let mut rows_col = col().w_full();
    for (idx, item) in list.iter().enumerate() {
        if item.sep_before {
            rows_col = rows_col.child(
                el().key(format!("tab-menu-sep-{idx}"))
                    .w_full()
                    .px(7.0)
                    .py(5.0)
                    .child(el().w_full().h(1.0).fill(pal.sep)),
            );
        }
        let selected = menu.highlight && menu.sel == idx && item.enabled;
        let is_back = item.action == Action::Back;
        let row_bg = if selected {
            if item.danger { pal.danger_bg } else { pal.hover_bg }
        } else {
            Color::TRANSPARENT
        };
        let text_color = if selected && item.danger { pal.danger_ink } else { pal.ink };
        let icon_color = if selected && item.danger { pal.danger_ink } else { pal.icon };
        let lead_el = match &item.lead {
            Lead::Icon(ic) => icon(ic, if is_back { 14.0 } else { 15.0 }).color(icon_color).shrink_by(0.0),
            Lead::SpaceDot(c) => {
                let ring = if l.dark { c.alpha(0.0) } else { crate::look::mix_oklab(*c, l.ink, 0.34) };
                row()
                    .size(15.0, 15.0)
                    .center()
                    .shrink_by(0.0)
                    .child(el().size(9.0, 9.0).radius(4.5).fill(*c).border(1.0, ring))
            }
            Lead::TabFavicon(tid) => favicon(s, &l, *tid, 15.0).shrink_by(0.0),
        };
        let label_el = text(item.label.clone())
            .font(l.font(13.0, if is_back { 500.0 } else { 400.0 }))
            .color(text_color)
            .truncate()
            .min_w(0.0)
            .shrink();

        let hinted = !item.submenu && (item.checked || !item.shortcut.is_empty());
        let mut r = row()
            .key(format!("tab-menu-item-{idx}"))
            .role("menuitem")
            .label(item.label.clone())
            .w_full()
            .h(ITEM_H)
            .px(10.0)
            .gap(11.0)
            .center_y()
            .radius(7.0)
            .fill(row_bg)
            .child(lead_el)
            // The label takes the room itself: a spacer would cost the row a second gap, and cut
            // “Let go of Space…” short of its key.
            .child(if hinted { label_el.grow(1.0) } else { label_el });

        if item.submenu {
            r = r.child(spacer()).child(icon(&icons::FORWARD, 13.0).color(pal.muted).shrink_by(0.0));
        } else if hinted {
            // A toggle that is on shows its check and the key that turns it off.
            if item.checked {
                r = r.child(icon(&icons::CHECK, 13.0).color(pal.muted).shrink_by(0.0));
            }
            if !item.shortcut.is_empty() {
                r = r.child(
                    text(item.shortcut.clone())
                        .font(l.font(12.0, 400.0))
                        .color(if selected && item.danger { pal.danger_ink.alpha(0.85) } else { pal.muted })
                        .shrink_by(0.0),
                );
            }
        }

        if item.enabled {
            let act = item.action;
            r = r
                .cursor(Cursor::Pointer)
                .on_pointer_move_local(move |s: &mut State, ev: PointerEvent, tx: &mut Tx| {
                    let pos = [ev.window_x, ev.window_y];
                    if let Some(m) = &mut s.tab_menu {
                        m.pointer_pos = Some(pos);
                        if m.last_pointer != Some(pos) {
                            m.last_pointer = Some(pos);
                            if !m.highlight || m.sel != idx {
                                m.sel = idx;
                                m.highlight = true;
                                tx.instant();
                            }
                        }
                    }
                })
                .on_press(move |s: &mut State, tx: &mut rune::Tx| s.run_tab_menu_action(act, tx));
        } else {
            r = r.aria_disabled(true).opacity(0.48).cursor(Cursor::Default);
        }
        rows_col = rows_col.child(r);
    }

    let max_body_h = (win_h - EDGE_PAD * 2.0 - CARD_PAD * 2.0).max(90.0);
    let body = col()
        .w_full()
        .max_h(max_body_h)
        .scroll(rune::ScrollSpec::default())
        .child(rows_col);

    let r = 13.0_f32;
    let mut glass_layer = col()
        .w_full()
        .padding(CARD_PAD)
        .radius(r)
        .clip_rounded(r)
        .fill(pal.bg)
        .border(1.0, pal.rim)
        .child(body);
    if blur {
        if s.bar_inline {
            glass_layer = glass_layer.backdrop_blur(18.0);
        } else {
            glass_layer = glass_layer.system_material(rune::SystemMaterial::Popover);
        }
    }

    let mut card = col()
        .key("tab-menu")
        .role("menu")
        .label(menu_label)
        .w(w)
        .radius(r)
        .focusable(true)
        .autofocus()
        .focus_ring(0.0, 0.0, Color::TRANSPARENT)
        .shade(Some(pal.shadow_far))
        .box_shadow(pal.shadow_near)
        .outline(1.0, 0.0, pal.border)
        .on_key(on_key)
        .on_press(|_s: &mut State| {})
        .on_secondary_press(|_s: &mut State, _, _| {})
        .modal_tx(true, |s: &mut State, tx| s.close_tab_menu(tx, true)) // sweep: allow, paired with backdrop outside-click dismissal below
        .child(glass_layer);

    if menu.highlight {
        card = card.active_descendant(format!("tab-menu-item-{}", menu.sel));
    }

    let dur = s.theme.motion.bar;
    if dur > 0.0 && !reduced_motion {
        let enter = Transition::scale(0.975).combined(Transition::opacity());
        card = card
            .transition(Transition::asymmetric(enter, Transition::opacity()))
            .transition_motion(Spring::new((dur * 0.65).max(0.08), 0.0), Spring::new(0.08, 0.0));
    } else {
        card = card.transition(Transition::none());
    }

    root.on_pointer_move_local(|s: &mut State, ev: PointerEvent, _| {
            if let Some(m) = &mut s.tab_menu {
                m.pointer_pos = Some([ev.window_x, ev.window_y]);
            }
        })
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.close_tab_menu(tx, false)) // sweep: allow, paired with modal dismissal above
        .on_secondary_press(|s: &mut State, _, tx| s.close_tab_menu(tx, false))
        .child(card.absolute(left, top))
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::wcag::{blend, wcag_contrast};

    #[test]
    fn menu_palettes_meet_wcag_aa_in_air_and_private_night() {
        let air = lointain_core::theme::Theme::default_theme();
        let night = crate::private::night(&air);
        for (name, theme, page_bg) in [("air", &air, Color::WHITE), ("private-night", &night, color("#12101A"))] {
            let l = Look::new(theme, theme.space_color(0));
            let p = palette(&l, true);
            let surf = blend(p.bg, page_bg);
            let hov = blend(p.hover_bg, surf);
            let danger_surf = blend(p.danger_bg, surf);
            assert!(wcag_contrast(p.ink, surf) >= 7.0, "{name}: ink on surface < 7.0");
            assert!(wcag_contrast(p.ink, hov) >= 4.5, "{name}: ink on hover < 4.5");
            assert!(wcag_contrast(p.muted, surf) >= 4.5, "{name}: muted shortcut on surface < 4.5");
            assert!(wcag_contrast(p.danger_ink, danger_surf) >= 4.5, "{name}: danger hover ink < 4.5");
        }
    }

    #[test]
    fn card_rect_places_beside_both_sidebar_sides_and_clamps_small_windows() {
        // Left sidebar regular tab [10, 260, 232, 34] on desktop 1320x860 -> opens right of tab at x=246.
        let r = card_rect([10.0, 260.0, 232.0, 34.0], false, MENU_W, 212.0, 1320.0, 860.0);
        assert_eq!(r, [246.0, 254.0, MENU_W, 212.0]);

        // Right sidebar regular tab [1078, 260, 232, 34] -> opens left of tab at x=1078 - 221 - 4 = 853.
        let rr = card_rect([1078.0, 260.0, 232.0, 34.0], true, MENU_W, 212.0, 1320.0, 860.0);
        assert_eq!(rr, [853.0, 254.0, MENU_W, 212.0]);

        // Bottom-most tab on 720x480 clamps vertically so bottom stays >= 8pt inside window.
        let sm = card_rect([10.0, 420.0, 232.0, 34.0], false, MENU_W, 212.0, 720.0, 480.0);
        assert!(sm[1] >= EDGE_PAD);
        assert!(sm[1] + sm[3] <= 480.0 - EDGE_PAD + 0.01);
        assert!(sm[0] + sm[2] <= 720.0 - EDGE_PAD + 0.01);

        // Right sidebar on 720x480: tab [478, 420, 232, 34] -> opens at x=268, stays inside [8..712].
        let sm_r = card_rect([478.0, 420.0, 232.0, 34.0], true, MENU_W, 212.0, 720.0, 480.0);
        assert!(sm_r[0] >= EDGE_PAD);
        assert!(sm_r[0] + sm_r[2] <= 478.0);
        assert!(sm_r[1] + sm_r[3] <= 480.0 - EDGE_PAD + 0.01);
    }

    #[test]
    fn truthful_disabled_states_private_and_split_restrictions() {
        let mut s = State::demo();
        let l = look(&s);
        let tabs: Vec<TabId> = s.b.current().tabs.clone();
        let bg = tabs[0];
        let mut m = TabMenu {
            target: MenuTarget::Tab(bg),
            tab: bg,
            section: Section::Root,
            sel: 0,
            highlight: false,
            anchor: [10.0, 200.0, 232.0, 34.0],
            return_key: format!("tab-{}", bg.0),
            keyboard: false,
            blurred: None,
            last_pointer: None,
            pointer_pos: None,
        };

        // Normal space with multiple spaces and tabs: all root items enabled; direct Mute tab and
        // More audio options submenu are present (Mute site & Mute other tabs live in MoreAudio).
        let root = entries(&s, &l, &m);
        assert!(root.iter().all(|e| e.enabled));
        assert!(root.iter().any(|e| e.label == "Pin tab"));
        assert!(root.iter().any(|e| e.label == "Keep" && !e.checked));
        assert!(root.iter().any(|e| e.label == "Move to folder"));
        assert!(root.iter().any(|e| e.label == "Split with"));
        assert!(root.iter().any(|e| e.label == "Mute tab" && e.action == Action::ToggleTabMute));
        assert!(root.iter().any(|e| e.label == "More audio options" && e.submenu && e.action == Action::OpenMoreAudio));
        assert!(!root.iter().any(|e| e.label == "Mute site" || e.label == "Mute other tabs"));
        // Regular tab Close tab is NOT danger-styled (red hover/focus is reserved for Remove from Space).
        assert!(!root.iter().find(|e| e.action == Action::CloseTab).unwrap().danger);

        // More audio options submenu holds Mute site (enabled) and Mute other tabs (truthfully disabled when none audible).
        m.section = Section::MoreAudio;
        let audio_sub = entries(&s, &l, &m);
        assert!(audio_sub.iter().any(|e| e.label == "Mute site" && e.enabled));
        assert!(audio_sub.iter().any(|e| e.label == "Mute other tabs" && !e.enabled));
        m.section = Section::Root;

        // Pinned tab shows "Unpin tab" (its only way back: no Keep row), "Close tab" (non-danger), "Remove from Space" (danger).
        let pin0 = s.b.current().pinned[0];
        m.target = MenuTarget::Tab(pin0);
        m.tab = pin0;
        let pin_root = entries(&s, &l, &m);
        assert!(pin_root.iter().any(|e| e.label == "Unpin tab"));
        assert!(pin_root.iter().any(|e| e.label == "Close tab" && !e.danger));
        assert!(pin_root.iter().any(|e| e.label == "Remove from Space" && e.danger));

        // Split tab shows "Separate tabs" instead of "Split with".
        s.b.split(tabs[0], tabs[1], Side::Right).unwrap();
        m.target = MenuTarget::Tab(tabs[0]);
        m.tab = tabs[0];
        let split_root = entries(&s, &l, &m);
        assert!(split_root.iter().any(|e| e.label == "Separate tabs"));
        assert!(!split_root.iter().any(|e| e.label == "Split with"));

        // Settings tab disables Reload, keeps Copy link enabled.
        s.open_settings();
        let set_id = s.b.current().active.unwrap();
        m.target = MenuTarget::Tab(set_id);
        m.tab = set_id;
        let set_root = entries(&s, &l, &m);
        assert!(!set_root.iter().find(|e| e.action == Action::Reload).unwrap().enabled);
        assert!(set_root.iter().find(|e| e.action == Action::CopyLink).unwrap().enabled);

        // Private space: Move to Space is disabled (no other private space); single private tab also disables Split with.
        let (priv_sp, _) = s.b.open_private("Private");
        let p1 = s.b.new_tab(priv_sp, "https://example.com/1").unwrap();
        let pl = look(&s);
        m.target = MenuTarget::Tab(p1);
        m.tab = p1;
        let priv_single = entries(&s, &pl, &m);
        assert!(!priv_single.iter().find(|e| e.action == Action::OpenMoveToSpace).unwrap().enabled);
        assert!(!priv_single.iter().find(|e| e.action == Action::OpenSplitWith).unwrap().enabled);

        // Adding a second private tab enables Split with (only with private tab) while Move to Space stays disabled.
        let p2 = s.b.new_tab(priv_sp, "https://example.com/2").unwrap();
        let priv_two = entries(&s, &pl, &m);
        assert!(!priv_two.iter().find(|e| e.action == Action::OpenMoveToSpace).unwrap().enabled);
        assert!(priv_two.iter().find(|e| e.action == Action::OpenSplitWith).unwrap().enabled);
        assert_eq!(split_targets(&s, p1), vec![p2]);
    }

    #[test]
    fn configured_shortcut_hints_reflect_keymap() {
        let mut s = State::demo();
        let km = lointain_core::keys::Keymap::parse(
            "\"page.reload\" = \"cmd+shift+r\"\n\"tab.close\" = \"\"\n\"tab.pin\" = \"cmd+p\"\n",
            &lointain_core::commands::Action::ALL.iter().map(|a| a.id()).collect::<Vec<_>>(),
        )
        .unwrap();
        s.set_keymap(km);
        let l = look(&s);
        let target = s.b.current().tabs[0];
        let m = TabMenu {
            target: MenuTarget::Tab(target),
            tab: target,
            section: Section::Root,
            sel: 0,
            highlight: false,
            anchor: [10.0, 200.0, 232.0, 34.0],
            return_key: format!("tab-{}", target.0),
            keyboard: false,
            blurred: None,
            last_pointer: None,
            pointer_pos: None,
        };
        let list = entries(&s, &l, &m);
        assert_eq!(list.iter().find(|e| e.action == Action::Reload).unwrap().shortcut, "⇧⌘R");
        assert_eq!(list.iter().find(|e| e.action == Action::TogglePin).unwrap().shortcut, "⌘P");
        assert_eq!(list.iter().find(|e| e.action == Action::CloseTab).unwrap().shortcut, "");
    }

    fn runtime_with(size: (f32, f32), tweak: impl FnOnce(&mut State)) -> (rune::Runtime<State>, std::rc::Rc<std::cell::RefCell<lointain_engine::seam::Replay>>) {
        let (engine, replay) = lointain_engine::seam::Replay::shared(vec![]);
        let mut s = State::demo();
        s.engine = engine;
        s.bar_inline = true;
        tweak(&mut s);
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = rune::App::new(crate::spec()).headless_runtime(size, rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        (rt, replay)
    }

    fn rect_of(rt: &rune::Runtime<State>, key: &str) -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("missing element {key:?}"))
            .rect
    }

    fn has_key(rt: &rune::Runtime<State>, key: &str) -> bool {
        rt.elements().iter().any(|e| e.key.as_deref() == Some(key) && !e.exiting)
    }

    fn focused_key(rt: &rune::Runtime<State>) -> Option<String> {
        rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
    }

    fn rclick_key(rt: &mut rune::Runtime<State>, key: &str) {
        let r = rect_of(rt, key);
        let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        rt.pointer_move(x, y);
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0);
    }

    fn click_key(rt: &mut rune::Runtime<State>, key: &str) {
        let r = rect_of(rt, key);
        let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0);
    }

    fn send_key(rt: &mut rune::Runtime<State>, key: Key, mods: rune::Mods) {
        rt.key(KeyEvent { key, mods });
        rt.frame(1.0 / 60.0);
        rt.frame(0.1);
    }

    #[test]
    fn direct_close_button_shows_on_active_hover_and_keyboard_focus_and_keeps_active_page() {
        let (mut rt, replay) = runtime_with(crate::WINDOW, |_| {});
        let active = rt.state.b.current().active.unwrap();
        let bg = rt.state.b.current().tabs.iter().copied().find(|&id| id != active).unwrap();

        // Active regular tab shows direct × at rest; inactive regular tab does not (and never shows •••).
        assert!(has_key(&rt, &format!("tab-close-{}", active.0)));
        assert!(!has_key(&rt, &format!("tab-close-{}", bg.0)));
        assert!(rt.elements().iter().all(|e| e.text.as_deref() != Some("•••")));

        // Hovering inactive tab reveals its direct ×.
        let r = rect_of(&rt, &format!("tab-{}", bg.0));
        rt.pointer_move(r[0] + 20.0, r[1] + 10.0);
        rt.frame(1.0 / 60.0);
        assert!(has_key(&rt, &format!("tab-close-{}", bg.0)));

        // Moving pointer away hides × again.
        rt.pointer_move(600.0, 400.0);
        rt.frame(1.0 / 60.0);
        assert!(!has_key(&rt, &format!("tab-close-{}", bg.0)));

        // Keyboard focus on inactive tab reveals its direct ×.
        rt.update(move |_, tx| tx.focus(format!("tab-{}", bg.0), true));
        rt.frame(1.0 / 60.0);
        assert!(has_key(&rt, &format!("tab-close-{}", bg.0)), "keyboard focus reveals × on inactive tab");

        // Clicking direct × on inactive tab closes it while keeping the active tab active.
        click_key(&mut rt, &format!("tab-close-{}", bg.0));
        assert!(rt.state.b.tab(bg).is_none(), "inactive tab closed");
        assert_eq!(rt.state.b.current().active, Some(active), "active page stayed active");
        assert!(replay.borrow().sent.contains(&Command::CloseTab(bg.0)));
        assert!(!replay.borrow().sent.contains(&Command::FocusPage(bg.0)));
    }

    #[test]
    fn right_click_background_tab_runs_reload_copy_pin_move_undo_split_separate_close_without_switching() {
        let (mut rt, replay) = runtime_with(crate::WINDOW, |_| {});
        let active = rt.state.b.current().active.unwrap();
        let bg = rt.state.b.current().tabs[2];
        assert_ne!(active, bg);
        let bg_url = rt.state.b.tab(bg).unwrap().url.clone();

        // 1. Right-click inactive tab: opens menu targeting bg WITHOUT switching active or starting a drag.
        rclick_key(&mut rt, &format!("tab-{}", bg.0));
        assert_eq!(rt.state.b.current().active, Some(active), "right-click must not switch active page");
        assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.tab), Some(bg));
        assert!(rt.state.drag.is_none());
        assert!(has_key(&rt, "tab-menu"));

        // Click Reload (item 0) -> sends Command::Reload(bg), active stays active.
        click_key(&mut rt, "tab-menu-item-0");
        assert!(rt.state.tab_menu.is_none());
        assert_eq!(rt.state.b.current().active, Some(active));
        assert!(replay.borrow().sent.contains(&Command::Reload(bg.0)));
        assert!(!replay.borrow().sent.contains(&Command::Reload(active.0)));

        // 2. Right-click inactive tab -> Copy link (item 1) -> copies bg URL, active stays active.
        rclick_key(&mut rt, &format!("tab-{}", bg.0));
        click_key(&mut rt, "tab-menu-item-1");
        assert_eq!(rt.state.b.current().active, Some(active));
        assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Link copied"));
        assert!(!bg_url.is_empty());

        // 3. Right-click inactive tab -> Pin tab -> pins bg, active stays active; then right-click pinned tile -> Unpin tab.
        rclick_key(&mut rt, &format!("tab-{}", bg.0));
        click_key(&mut rt, "tab-menu-item-2");
        assert!(rt.state.b.current().pinned.contains(&bg));
        assert_eq!(rt.state.b.current().active, Some(active));
        rclick_key(&mut rt, &format!("pin-{}", bg.0));
        assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.tab), Some(bg));
        assert_eq!(rt.state.b.current().active, Some(active));
        assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Unpin tab")));
        // On a pinned tab, Unpin tab is item 4 (after Reload, Copy link, Return to original, Update saved URL).
        click_key(&mut rt, "tab-menu-item-4");
        assert!(!rt.state.b.current().pinned.contains(&bg));
        assert!(rt.state.b.current().tabs.contains(&bg));
        assert_eq!(rt.state.b.current().active, Some(active));

        // 4. Right-click inactive tab -> Move to Space (item 5) -> Work -> moves bg with Undo toast, active stays active -> click Undo restores bg!
        let personal = rt.state.b.active_space;
        let work = rt.state.b.spaces[1].id;
        rclick_key(&mut rt, &format!("tab-{}", bg.0));
        click_key(&mut rt, "tab-menu-item-5"); // Move to Space
        assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.section), Some(Section::MoveToSpace));
        click_key(&mut rt, "tab-menu-item-1"); // Work
        assert_eq!(rt.state.b.tab(bg).unwrap().space, work);
        assert_eq!(rt.state.b.current().active, Some(active), "moving inactive tab keeps current page active");
        assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Moved to Work"));
        assert!(has_key(&rt, "toast-action"), "Undo button must appear");
        click_key(&mut rt, "toast-action");
        assert_eq!(rt.state.b.tab(bg).unwrap().space, personal, "Undo restores tab to original space");
        assert_eq!(rt.state.b.current().active, Some(active));

        // 5. Right-click bg -> Split with (item 6) -> pick another tab -> creates split; then right-click split half -> Separate tabs.
        rclick_key(&mut rt, &format!("tab-{}", bg.0));
        click_key(&mut rt, "tab-menu-item-6"); // Split with
        assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.section), Some(Section::SplitWith));
        click_key(&mut rt, "tab-menu-item-1"); // first candidate tab
        assert!(rt.state.b.current().split_of(bg).is_some(), "bg is now in a split");
        rclick_key(&mut rt, &format!("tab-{}", bg.0));
        assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Separate tabs")));
        click_key(&mut rt, "tab-menu-item-6"); // Separate tabs
        assert!(rt.state.b.current().split_of(bg).is_none(), "split separated");

        // 6. Select active again, right-click bg -> Close tab (item 9, after Mute tab + More audio options) -> closes bg while keeping active page active.
        rt.update(move |s, _| s.select(active));
        rt.frame(1.0);
        rclick_key(&mut rt, &format!("tab-{}", bg.0));
        click_key(&mut rt, "tab-menu-item-9"); // Close tab
        assert!(rt.state.b.tab(bg).is_none());
        assert_eq!(rt.state.b.current().active, Some(active));
    }

    #[test]
    fn keyboard_invocation_navigation_submenu_escape_focus_restoration_and_outside_click() {
        let (mut rt, _) = runtime_with(crate::WINDOW, |_| {});
        let active = rt.state.b.current().active.unwrap();
        let bg = rt.state.b.current().tabs[2];
        let bg_key = format!("tab-{}", bg.0);

        // Focus inactive regular tab and invoke context menu via Shift+F10.
        rt.window_focus(true);
        rt.update({
            let k = bg_key.clone();
            move |_, tx| tx.focus(k, true)
        });
        rt.frame(1.0 / 60.0);
        send_key(&mut rt, Key::Function(10), rune::Mods { shift: true, ..Default::default() });
        assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.tab), Some(bg));
        assert_eq!(rt.state.b.current().active, Some(active), "Shift+F10 does not switch active tab");
        assert!(rt.state.tab_menu.as_ref().unwrap().keyboard);

        // Navigate Down to Move to Space (index 5), press Right to enter submenu, Left to return to root.
        for _ in 0..5 {
            send_key(&mut rt, Key::Down, rune::Mods::default());
        }
        assert_eq!(rt.state.tab_menu.as_ref().unwrap().sel, 5);
        send_key(&mut rt, Key::Right, rune::Mods::default());
        assert_eq!(rt.state.tab_menu.as_ref().unwrap().section, Section::MoveToSpace);
        send_key(&mut rt, Key::Left, rune::Mods::default());
        assert_eq!(rt.state.tab_menu.as_ref().unwrap().section, Section::Root);
        assert_eq!(rt.state.tab_menu.as_ref().unwrap().sel, 5, "returning from submenu keeps trigger selected");

        // Navigate Down to More audio options (index 8), press Right to enter submenu, Left to return to root.
        for _ in 0..3 {
            send_key(&mut rt, Key::Down, rune::Mods::default());
        }
        assert_eq!(rt.state.tab_menu.as_ref().unwrap().sel, 8);
        send_key(&mut rt, Key::Right, rune::Mods::default());
        assert_eq!(rt.state.tab_menu.as_ref().unwrap().section, Section::MoreAudio);
        send_key(&mut rt, Key::Left, rune::Mods::default());
        assert_eq!(rt.state.tab_menu.as_ref().unwrap().section, Section::Root);
        assert_eq!(rt.state.tab_menu.as_ref().unwrap().sel, 8, "returning from More audio options keeps trigger selected");

        // Escape dismisses root menu and restores focus to triggering tab!
        send_key(&mut rt, Key::Escape, rune::Mods::default());
        assert!(rt.state.tab_menu.is_none());
        assert_eq!(focused_key(&rt).as_deref(), Some(bg_key.as_str()), "Escape restores focus to triggering tab");

        // ContextMenu key on pinned tab opens menu targeting pin without switching active, Escape restores focus to pin.
        let pin = rt.state.b.current().pinned[0];
        let pin_key = format!("pin-{}", pin.0);
        rt.update({
            let k = pin_key.clone();
            move |_, tx| tx.focus(k, true)
        });
        rt.frame(1.0 / 60.0);
        send_key(&mut rt, Key::ContextMenu, rune::Mods::default());
        assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.tab), Some(pin));
        assert_eq!(rt.state.b.current().active, Some(active));
        send_key(&mut rt, Key::Escape, rune::Mods::default());
        assert!(rt.state.tab_menu.is_none());
        assert_eq!(focused_key(&rt).as_deref(), Some(pin_key.as_str()), "Escape restores focus to pinned tile");

        // Outside click over the page dismisses the open menu cleanly.
        rclick_key(&mut rt, &bg_key);
        assert!(rt.state.tab_menu.is_some());
        rt.pointer_move(800.0, 400.0);
        rt.pointer_down(800.0, 400.0);
        rt.pointer_up(800.0, 400.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.tab_menu.is_none(), "outside click dismisses menu");
    }

    #[test]
    fn a_menu_opened_and_closed_with_the_mouse_leaves_no_focus_ring() {
        let (mut rt, _) = runtime_with(crate::WINDOW, |_| {});
        rt.window_focus(true);
        let bg = rt.state.b.current().tabs[2];
        let bg_key = format!("tab-{}", bg.0);
        let sidebar_w = rect_of(&rt, &bg_key)[2];
        for (x, y) in [(800.0, 400.0), (sidebar_w * 0.5, 600.0)] {
            rclick_key(&mut rt, &bg_key);
            assert!(rt.state.tab_menu.is_some());
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            for _ in 0..3 {
                rt.frame(1.0 / 60.0);
            }
            assert!(rt.state.tab_menu.is_none(), "a click at ({x}, {y}) dismisses the menu");
            let ringed: Vec<_> = rt.elements().into_iter().filter(|e| e.focus_visible).filter_map(|e| e.key).collect();
            assert!(ringed.is_empty(), "a click at ({x}, {y}) leaves a focus ring on {ringed:?}");
        }
    }

    #[test]
    fn private_night_small_window_and_right_sidebar_layout_and_restrictions() {
        // 1. Private Night: Move to Space is disabled and skipped by keyboard nav; Split with only lists private tabs.
        let (mut rt, _) = runtime_with((720.0, 480.0), |s| {
            let (p, _) = s.b.open_private("Private");
            for (u, t) in [("https://mail.proton.me/", "Proton Mail"), ("https://example.org/", "Example")] {
                let id = s.b.new_tab(p, u).unwrap();
                s.b.tab_mut(id).unwrap().title = t.into();
                s.b.tab_mut(id).unwrap().loading = false;
            }
        });
        let p0 = rt.state.b.current().tabs[0];
        let p1 = rt.state.b.current().tabs[1];
        rclick_key(&mut rt, &format!("tab-{}", p0.0));
        assert_eq!(rt.state.b.current().active, Some(p1));
        let menu_r = rect_of(&rt, "tab-menu");
        assert!(menu_r[0] >= EDGE_PAD && menu_r[0] + menu_r[2] <= 720.0 - EDGE_PAD + 0.5);
        assert!(menu_r[1] >= EDGE_PAD && menu_r[1] + menu_r[3] <= 480.0 - EDGE_PAD + 0.5);

        // Keyboard Down from Move to folder (4) skips disabled Move to Space (5) and lands on Split with (6).
        rt.state.tab_menu.as_mut().unwrap().sel = 4;
        rt.state.tab_menu.as_mut().unwrap().highlight = true;
        send_key(&mut rt, Key::Down, rune::Mods::default());
        assert_eq!(rt.state.tab_menu.as_ref().unwrap().sel, 6, "disabled Move to Space skipped in private space");

        // Opening Split with lists ONLY the other private tab (p1), never normal-space tabs.
        send_key(&mut rt, Key::Right, rune::Mods::default());
        assert_eq!(rt.state.tab_menu.as_ref().unwrap().section, Section::SplitWith);
        let l = look(&rt.state);
        let sub = entries(&rt.state, &l, rt.state.tab_menu.as_ref().unwrap());
        assert_eq!(sub.len(), 2, "Back + 1 other private tab only");
        assert_eq!(sub[1].action, Action::SplitWith(p1));

        // 2. Right sidebar on 720x480: menu anchors to the LEFT of the right sidebar and stays inside window.
        let (mut rt_r, _) = runtime_with((720.0, 480.0), |s| {
            s.config.sidebar.side = "right".into();
        });
        let bg_r = rt_r.state.b.current().tabs[2];
        let tab_r = rect_of(&rt_r, &format!("tab-{}", bg_r.0));
        rclick_key(&mut rt_r, &format!("tab-{}", bg_r.0));
        let menu_rr = rect_of(&rt_r, "tab-menu");
        assert!(menu_rr[0] + menu_rr[2] <= tab_r[0], "right-sidebar menu opens left of sidebar: menu={menu_rr:?} tab={tab_r:?}");
        assert!(menu_rr[0] >= EDGE_PAD && menu_rr[1] >= EDGE_PAD && menu_rr[1] + menu_rr[3] <= 480.0 - EDGE_PAD + 0.5);
    }

    #[test]
    fn kept_tab_close_vs_remove_from_space_fits_compact_and_preserves_undo() {
        let (mut rt, _) = runtime_with((720.0, 480.0), |s| {
            let kept = s.b.current().tabs[0];
            s.b.keep_tab(kept).unwrap();
        });
        let kept = rt.state.b.current().kept[0];
        let active = rt.state.b.current().active.unwrap();
        assert_ne!(kept, active);

        // Open kept tab menu on compact 720x480: all 13 rows fit without clipping Remove from Space.
        rclick_key(&mut rt, &format!("tab-{}", kept.0));
        let l = look(&rt.state);
        let list = entries(&rt.state, &l, rt.state.tab_menu.as_ref().unwrap());
        let close_idx = list.iter().position(|e| e.label == "Close tab").unwrap();
        let remove_idx = list.iter().position(|e| e.label == "Remove from Space").unwrap();
        assert!(!list[close_idx].danger, "Close tab must not use danger styling");
        assert!(list[remove_idx].danger, "Remove from Space must use danger styling");

        let menu_r = rect_of(&rt, "tab-menu");
        let rm_r = rect_of(&rt, &format!("tab-menu-item-{remove_idx}"));
        assert!(rm_r[1] + rm_r[3] <= menu_r[1] + menu_r[3] + 0.5, "Remove from Space fits inside compact menu card: rm={rm_r:?} menu={menu_r:?}");
        assert!(menu_r[1] + menu_r[3] <= 480.0 - EDGE_PAD + 0.5, "compact kept menu stays inside 720x480");

        // 1. "Close tab" closes the running page immediately while keeping the saved link in the Space + offers Undo.
        click_key(&mut rt, &format!("tab-menu-item-{close_idx}"));
        assert!(rt.state.b.tab(kept).is_some(), "saved link stays in Space");
        assert!(!rt.state.b.tab(kept).unwrap().open, "running page is closed");
        assert_eq!(rt.state.b.current().active, Some(active));
        assert!(rt.state.undo.is_some(), "Close tab offers Undo");

        // 2. Reopen menu on closed kept tab: only Remove from Space appears (not Close tab) and removes immediately with Undo.
        rclick_key(&mut rt, &format!("tab-{}", kept.0));
        let list2 = entries(&rt.state, &l, rt.state.tab_menu.as_ref().unwrap());
        assert!(!list2.iter().any(|e| e.label == "Close tab"));
        let rm_idx2 = list2.iter().position(|e| e.label == "Remove from Space").unwrap();
        click_key(&mut rt, &format!("tab-menu-item-{rm_idx2}"));
        assert!(rt.state.b.tab(kept).is_none(), "Remove from Space deletes saved link");
        assert!(rt.state.undo.is_some(), "Remove from Space offers Undo");
    }
}
