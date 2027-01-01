//! Native Close & Undo helpers and compact confirmation popups for letting a Space go and for
//! deleting a Space, or anything on the shelf, for good (spec 14).
//!
//! - Single and bulk tab close always execute immediately without an added confirmation dialog,
//!   posting a small Undo notification pill with targeted restore (preserving unrelated edits,
//!   kept/pinned links, and private isolation).
//! - Letting a normal Space go and deleting for good use compact centered confirmation
//!   popups with truthful consequences, safe cancellation (`Cancel`, `Escape`, backdrop click,
//!   and initial focus on `Cancel` so accidental `Enter` never destroys data), and dispatch
//!   through `archive_space`, `delete_from_shelf`, and `delete_confirmed_space`. Letting the
//!   private Space go ends private browsing (`end_private`), asked the same way.
//!
//! Live runs render the popup inside the shared full-window overlay (`bar_window`) above native
//! CEF child windows; headless snapshots and tests (`s.bar_inline`) draw the identical layer
//! inline in the main window.

use crate::look::Text;
use lointain_core::shelf::ShelfId;
use lointain_core::{ArchivedSpace, Placement, Section, Space, SpaceId, Split, Tab, TabId};
use lointain_ui::button::Button;
use lointain_ui::dialog::Dialog;
use lointain_ui::labels::Badge;
use rune::{Color, Cx, El, Key, KeyEvent, Tx, col, el, text};

use crate::drag::{ClosedTabRestore, Undo, UndoKind};
use crate::icons;
use crate::look::{Look, color};
use crate::state::State;

/// Compact confirmation popup target for destructive or Space-hiding actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpaceConfirm {
    /// Confirm letting a normal Space go (recoverable from the shelf or with immediate Undo).
    Archive {
        space: SpaceId,
        return_focus: Option<String>,
    },
    /// Confirm deleting something from the shelf for good (irreversible; history stays intact).
    DeleteShelved {
        item: ShelfId,
        /// What was typed on the shelf, to return to if cancelled.
        return_filter: Option<String>,
        return_focus: Option<String>,
    },
    /// Confirm permanently deleting an active normal Space.
    DeleteSpace {
        space: SpaceId,
        return_focus: Option<String>,
    },
    /// Confirm ending private browsing: its pages, cookies and sign-ins go (irreversible).
    EndPrivate {
        return_focus: Option<String>,
    },
    /// Confirm signing a normal Space out of every site (a new, empty cookie jar; irreversible).
    SignOut {
        space: SpaceId,
        return_focus: Option<String>,
    },
    /// Confirm a move between Spaces that reloads a busy page (a call, media, typed text, a
    /// download): `title` is the busy tab's, `why` says what it is doing, `others` how many more
    /// busy tabs go with it.
    MoveBusy {
        op: crate::jars::MoveOp,
        title: String,
        why: String,
        dst: String,
        others: usize,
    },
    /// Confirm forgetting kept logins (jars no Space uses, by the name they were last used
    /// with): their folders go at the next start (irreversible).
    ForgetJars {
        jars: Vec<(String, u64)>,
        return_focus: Option<String>,
    },
    /// Not a question: the full answer of a task's run, to read and copy (`answer.rs`).
    Answer {
        folder: lointain_core::FolderId,
    },
}

/// Heading and copy for forgetting kept logins: "Forget the logins Side used?"
pub fn forget_jars_copy(jars: &[(String, u64)]) -> (String, String) {
    let title = match jars {
        [(name, _)] if !name.is_empty() => format!("Forget the logins {name} used?"),
        [_] => "Forget these unused logins?".to_string(),
        _ => format!("Forget {} sets of unused logins?", jars.len()),
    };
    let body = "No Space uses them now. Their cookies, site data, saved passwords and autofill are deleted when Lointain next starts. A Space never takes them back by itself. This can\u{2019}t be undone.".to_string();
    (title, body)
}

/// Pre-close snapshot of a single tab so targeted Undo can restore exact placement, folder
/// membership, splits, and activity without clobbering unrelated edits.
#[derive(Clone, Debug)]
pub struct SingleCloseCapture {
    pub space: SpaceId,
    pub private: bool,
    pub tab: Tab,
    pub placement: Placement,
    pub index: usize,
    pub fallback_section: Section,
    pub splits: Vec<Split>,
    pub was_active: Option<TabId>,
}

/// Captures a single tab's pre-close context before `Browser::close_page` mutates the model.
pub fn capture_single_close(s: &State, id: TabId) -> Option<SingleCloseCapture> {
    let tab = s.b.tab(id)?.clone();
    let sp = s.b.space(tab.space)?;
    let (placement, index) = sp.placement_of(id)?;
    let fallback_section = if sp.is_preserved(id) { Section::Kept } else { Section::Regular };
    let splits = sp
        .splits
        .iter()
        .copied()
        .filter(|split| split.a == id || split.b == id)
        .collect();
    let was_active = sp.active.filter(|&a| a == id);
    Some(SingleCloseCapture {
        space: tab.space,
        private: sp.private,
        tab,
        placement,
        index,
        fallback_section,
        splits,
        was_active,
    })
}

/// Builds a targeted `Undo` entry for a single closed tab (regular removal or preserved link close).
pub fn single_close_undo(cap: SingleCloseCapture, kept_closed: bool) -> (Undo, &'static str) {
    let note = single_close_undo_note(kept_closed);
    let entry = if kept_closed {
        ClosedTabRestore::KeptClosed {
            id: cap.tab.id,
            prev_url: cap.tab.url,
            prev_title: cap.tab.title,
        }
    } else {
        ClosedTabRestore::Removed {
            tab: cap.tab,
            placement: cap.placement,
            index: cap.index,
            fallback_section: cap.fallback_section,
        }
    };
    let undo = Undo {
        kind: UndoKind::BulkCloseTabs {
            space: cap.space,
            private: cap.private,
            entries: vec![entry],
            splits: cap.splits,
            was_active: cap.was_active,
        },
        note: note.into(),
        landed: None,
    };
    (undo, note)
}

/// Short, calm Undo toast label for closing a single tab.
pub fn single_close_undo_note(kept_closed: bool) -> &'static str {
    if kept_closed { "Tab closed · Link kept" } else { "Tab closed" }
}

/// Short, calm Undo toast label for closing one or more selected tabs in bulk.
pub fn bulk_close_undo_note(count: usize, kept_closed_any: bool) -> String {
    match (count, kept_closed_any) {
        (1, true) => "Tab closed · Link kept".to_string(),
        (1, false) => "Tab closed".to_string(),
        (n, true) => format!("{n} tabs closed · Links kept"),
        (n, false) => format!("{n} tabs closed"),
    }
}

/// Formats truthful item counts (kept/pinned links, regular tabs, folders) as natural English.
pub fn truthful_counts(kept_and_pinned: usize, regular_tabs: usize, folders: usize) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if kept_and_pinned > 0 {
        parts.push(format!("{kept_and_pinned} kept link{}", if kept_and_pinned == 1 { "" } else { "s" }));
    }
    if regular_tabs > 0 {
        parts.push(format!("{regular_tabs} tab{}", if regular_tabs == 1 { "" } else { "s" }));
    }
    if folders > 0 {
        parts.push(format!("{folders} folder{}", if folders == 1 { "" } else { "s" }));
    }
    match parts.len() {
        0 => None,
        1 => Some(parts.remove(0)),
        2 => Some(format!("{} and {}", parts[0], parts[1])),
        _ => Some(format!("{}, {} and {}", parts[0], parts[1], parts[2])),
    }
}

fn space_item_counts(sp: &Space) -> (usize, usize, usize) {
    let kept_and_pinned = sp.pinned.len()
        + sp.kept.len()
        + sp.folders.iter().filter(|f| f.section == Section::Kept).map(|f| f.tabs.len()).sum::<usize>();
    let regular_tabs = sp.tabs.len()
        + sp.folders.iter().filter(|f| f.section == Section::Regular).map(|f| f.tabs.len()).sum::<usize>();
    let folders = sp.folders.len();
    (kept_and_pinned, regular_tabs, folders)
}

fn archived_item_counts(arch: &ArchivedSpace) -> (usize, usize, usize) {
    let kept_and_pinned = arch.kept_link_count();
    let regular_tabs = arch.regular_tab_count();
    let folders = arch.folder_count();
    (kept_and_pinned, regular_tabs, folders)
}

/// Truthful heading and consequence copy for letting a normal Space go.
pub fn let_go_copy(sp: &Space) -> (String, String) {
    let title = format!("Let go of {}?", sp.name);
    let (kept, tabs, folders) = space_item_counts(sp);
    let what = truthful_counts(kept, tabs, folders);
    let (leaves, them) = match &what {
        Some(items) => (format!("{items} will leave the sidebar"), "them"),
        None => ("This Space will leave the sidebar".into(), "it"),
    };
    let text = if tabs + kept > 0 { " Text typed in its pages is kept for a few minutes only." } else { "" };
    (title, format!("{leaves}. Restore {them} from the shelf in the command bar; the Space stays signed in for then.{text}"))
}

/// Heading and copy for deleting a folder or a closed tab from the shelf; `kept_text`: a page
/// with typed text still waits with it.
fn delete_shelved_copy(name: &str, what: Option<String>, kept_text: bool) -> (String, String) {
    let title = format!("Delete “{name}” permanently?");
    let text = if kept_text { ", with the text still kept in it" } else { "" };
    let gone = match what {
        Some(items) => format!("The folder and {items} will be deleted{text}."),
        None => format!("This leaves the shelf for good{text}."),
    };
    (title, format!("{gone} Browsing history is unchanged. This can’t be undone."))
}

/// Truthful heading and consequence copy for permanently deleting a Space from the shelf.
pub fn delete_archived_copy(arch: &ArchivedSpace) -> (String, String) {
    let title = format!("Delete {} permanently?", arch.name);
    let (kept, tabs, folders) = archived_item_counts(arch);
    let body = if arch.jar == lointain_core::JarId::ORIGINAL {
        let what = truthful_counts(kept, tabs, folders).unwrap_or_else(|| "This Space".into());
        format!("{what} will be deleted, with its cookies, saved passwords and autofill. {ORIGINAL_STAYS} Browsing history is unchanged. This can’t be undone.")
    } else {
        match truthful_counts(kept, tabs, folders) {
            Some(items) => format!("{items} will be deleted, with this Space’s logins and cookies. Browsing history is unchanged. This can’t be undone."),
            None => "This Space will be deleted, with its logins and cookies. Browsing history is unchanged. This can’t be undone.".into(),
        }
    };
    (title, body)
}

/// What stays when the Space on the original profile is deleted: the profile itself is never
/// given to a Space again, and keeps only what Web Store extensions need (with what sites stored
/// there, which no Space reads any more).
pub const ORIGINAL_STAYS: &str = "Extensions from the Web Store stay installed, and some site data and permissions stay on this Mac.";

/// Truthful heading and consequence copy for permanently deleting an active normal Space.
pub fn delete_space_copy(sp: &Space) -> (String, String) {
    let title = format!("Delete {} permanently?", sp.name);
    let (kept, tabs, folders) = space_item_counts(sp);
    // The Space on the original profile: the profile is never given to a Space again, its
    // sign-ins go, and what Web Store extensions need stays. Say exactly that.
    let body = if sp.jar == lointain_core::JarId::ORIGINAL {
        let what = truthful_counts(kept, tabs, folders).unwrap_or_else(|| "This Space".into());
        format!("{what} will be removed, with its cookies, saved passwords and autofill. {ORIGINAL_STAYS} Browsing history is unchanged. This can’t be undone.")
    } else {
        match truthful_counts(kept, tabs, folders) {
            Some(items) => format!("{items} will be removed, with this Space’s logins and cookies. Browsing history is unchanged. This can’t be undone."),
            None => "This Space will be deleted, with its logins and cookies. Browsing history is unchanged. This can’t be undone.".into(),
        }
    };
    (title, body)
}

/// Heading and copy for ending private browsing, which is letting go of the private Space.
pub fn end_private_copy(sp: &Space) -> (String, String) {
    let (kept, tabs, folders) = space_item_counts(sp);
    let what = truthful_counts(kept, tabs, folders).unwrap_or_else(|| "This Space".into());
    ("End private browsing?".into(), format!("{what} will close, and this session’s cookies and sign-ins are deleted. Downloaded files stay on your Mac. This can’t be undone."))
}

/// Heading and copy for a move that reloads a busy page: "Move and reload Inbox? It's in a
/// call; it will reload with Work's logins."
pub fn move_busy_copy(title: &str, why: &str, dst: &str, others: usize) -> (String, String) {
    let title = match others {
        0 => format!("Move and reload {title}?"),
        1 => format!("Move and reload {title} and 1 other tab?"),
        n => format!("Move and reload {title} and {n} other tabs?"),
    };
    (title, format!("It\u{2019}s {why}; it will reload with {dst}\u{2019}s logins."))
}

/// Truthful heading and consequence copy for resetting a Space's logins and site data: it
/// gets a new, empty profile, so everything that lived in its old one goes, listed. The Space on
/// the original profile keeps that profile (its extensions live there): it is emptied in place,
/// cookies at once, saved passwords and autofill at the next start; sites' own storage stays
/// (extensions keep their data there too), and the dialog says so.
fn reset_body(sp: &Space, l: &Look, pal: &ConfirmPalette) -> El {
    let groups: &[(&str, &str)] = if sp.jar == lointain_core::JarId::ORIGINAL {
        &[
            ("Now", "Cookies are cleared and open pages reload."),
            ("Next time Lointain starts", "Saved passwords and autofill are deleted, including anything you save between now and then."),
            ("What stays", "Extensions, site permissions and local site storage. Some sites may keep you signed in."),
        ]
    } else {
        &[
            ("What’s deleted", "Saved passwords, autofill, cookies, site data, site permissions and extensions added in this Space."),
            ("What happens next", "You’ll be signed out of every site in this Space and open pages will reload."),
        ]
    };
    let heading = |label: &'static str| text(label).font(l.font(Text::Body, 600.0)).color(pal.ink).wrap().w_full();
    let mut body = col().key("confirm-body").w_full().gap(10.0);
    for &(label, detail) in groups {
        body = body.child(
            col().w_full().gap(3.0)
                .child(heading(label))
                .child(text(detail).font(l.font(Text::Body, 440.0)).color(pal.muted).wrap().w_full()),
        );
    }
    body.child(heading("Other Spaces are unaffected. This can’t be undone."))
}

impl State {
    /// Opens the compact confirmation popup for letting normal Space `space` go.
    /// Refuses in Private browsing or when `space` is the last normal Space.
    pub fn open_archive_space_popup(&mut self, space: SpaceId, return_focus: Option<String>, tx: &mut Tx) -> bool {
        self.open_archive_space_popup_from(space, return_focus, crate::surfaces::OpenOrigin::WindowUi, tx)
    }

    pub(crate) fn open_archive_space_popup_from(&mut self, space: SpaceId, return_focus: Option<String>, origin: crate::surfaces::OpenOrigin, tx: &mut Tx) -> bool {
        if self.b.in_private() || !self.b.space(space).is_some_and(|s| !s.private) {
            return false;
        }
        if !self.b.can_archive_normal() {
            self.notify("The last Space stays: make another one first");
            return false;
        }
        if !self.prepare_for_confirm(origin, tx) {
            return false;
        }
        self.confirm = Some(SpaceConfirm::Archive { space, return_focus });
        self.show_confirm_overlay(tx);
        true
    }

    /// Asks before ending private browsing, from inside it or from its dot in another Space. An
    /// empty session holds nothing to lose: it ends at once.
    pub fn open_end_private_popup(&mut self, return_focus: Option<String>, tx: &mut Tx) -> bool {
        self.open_end_private_popup_from(return_focus, crate::surfaces::OpenOrigin::WindowUi, tx)
    }

    pub(crate) fn open_end_private_popup_from(&mut self, return_focus: Option<String>, origin: crate::surfaces::OpenOrigin, tx: &mut Tx) -> bool {
        let Some(sp) = self.b.private_space().and_then(|id| self.b.space(id)) else { return false };
        if self.would_refuse_open(crate::surfaces::Surface::Confirm, origin) {
            return false;
        }
        if sp.is_empty() {
            self.end_private();
            return false;
        }
        if !self.prepare_for_confirm(origin, tx) {
            return false;
        }
        self.confirm = Some(SpaceConfirm::EndPrivate { return_focus });
        self.show_confirm_overlay(tx);
        true
    }

    /// Opens the compact confirmation popup for deleting `item` from the shelf for good. Refuses in
    /// Private browsing or when it is not there any more.
    pub fn open_delete_shelved_popup(&mut self, item: ShelfId, return_filter: Option<String>, return_focus: Option<String>, tx: &mut Tx) -> bool {
        if self.b.in_private() || self.shelf_name(item).is_none() {
            return false;
        }
        if !self.prepare_for_confirm(crate::surfaces::OpenOrigin::WindowUi, tx) {
            return false;
        }
        self.confirm = Some(SpaceConfirm::DeleteShelved { item, return_filter, return_focus });
        self.show_confirm_overlay(tx);
        true
    }

    /// Opens the compact confirmation popup for permanently deleting normal Space `space`.
    /// Refuses in Private browsing or when `space` is the last normal Space.
    pub fn open_delete_space_popup(&mut self, space: SpaceId, return_focus: Option<String>, tx: &mut Tx) -> bool {
        self.open_delete_space_popup_from(space, return_focus, crate::surfaces::OpenOrigin::WindowUi, tx)
    }

    pub(crate) fn open_delete_space_popup_from(&mut self, space: SpaceId, return_focus: Option<String>, origin: crate::surfaces::OpenOrigin, tx: &mut Tx) -> bool {
        if self.b.in_private() || !self.b.space(space).is_some_and(|s| !s.private) {
            return false;
        }
        if !self.b.can_archive_normal() {
            self.notify("The last Space stays: make another one first");
            return false;
        }
        if !self.prepare_for_confirm(origin, tx) {
            return false;
        }
        self.confirm = Some(SpaceConfirm::DeleteSpace { space, return_focus });
        self.show_confirm_overlay(tx);
        true
    }

    /// Opens the compact confirmation popup for resetting normal Space `space`'s logins and site
    /// data. Works during private browsing too (it names the Space); refuses the private one.
    pub fn open_sign_out_space_popup(&mut self, space: SpaceId, return_focus: Option<String>, tx: &mut Tx) -> bool {
        self.open_sign_out_space_popup_from(space, return_focus, crate::surfaces::OpenOrigin::WindowUi, tx)
    }

    pub(crate) fn open_sign_out_space_popup_from(&mut self, space: SpaceId, return_focus: Option<String>, origin: crate::surfaces::OpenOrigin, tx: &mut Tx) -> bool {
        if !self.b.space(space).is_some_and(|s| !s.private) {
            return false;
        }
        if !self.prepare_for_confirm(origin, tx) {
            return false;
        }
        self.confirm = Some(SpaceConfirm::SignOut { space, return_focus });
        self.show_confirm_overlay(tx);
        true
    }

    /// Asks before forgetting kept logins (Settings → Spaces and logins, the bar).
    pub(crate) fn open_forget_jars_popup(&mut self, jars: Vec<(String, u64)>, return_focus: Option<String>, tx: &mut Tx) {
        self.open_forget_jars_popup_from(jars, return_focus, crate::surfaces::OpenOrigin::WindowUi, tx);
    }

    pub(crate) fn open_forget_jars_popup_from(&mut self, jars: Vec<(String, u64)>, return_focus: Option<String>, origin: crate::surfaces::OpenOrigin, tx: &mut Tx) {
        if jars.is_empty() {
            self.notify("No unused logins: every set belongs to a Space");
            return;
        }
        if !self.prepare_for_confirm(origin, tx) {
            return;
        }
        self.confirm = Some(SpaceConfirm::ForgetJars { jars, return_focus });
        self.show_confirm_overlay(tx);
    }

    /// Asks before a move between Spaces reloads a busy page (see `jars.rs`).
    pub(crate) fn open_move_busy_popup(&mut self, op: crate::jars::MoveOp, title: String, why: String, dst: String, others: usize, tx: &mut Tx) {
        if !self.prepare_for_confirm(crate::surfaces::OpenOrigin::WindowUi, tx) {
            return;
        }
        self.confirm = Some(SpaceConfirm::MoveBusy { op, title, why, dst, others });
        self.show_confirm_overlay(tx);
    }

    /// Opens the answer of the task on `fid` over the page.
    pub(crate) fn open_answer_popup(&mut self, fid: lointain_core::FolderId, tx: &mut Tx) {
        if !self.prepare_for_confirm(crate::surfaces::OpenOrigin::WindowUi, tx) {
            return;
        }
        self.confirm = Some(SpaceConfirm::Answer { folder: fid });
        self.engine.send(lointain_engine::Command::FocusUi);
        crate::sync_bar_overlay(self, false, tx);
        tx.focus_when_shown("answer-copy", false);
        tx.animated();
    }

    /// Copies the whole answer of the task on `fid`.
    pub(crate) fn copy_answer(&mut self, fid: lointain_core::FolderId, tx: &mut Tx) {
        let whole = |f: &lointain_core::Folder| f.task.as_deref().map(crate::agent_task::answer_text).or_else(|| crate::agent_task::said(f));
        let Some(text) = self.b.folder_space(fid).and_then(|sp| whole(self.b.space(sp)?.folder(fid)?)) else { return };
        tx.copy(text);
        self.notify_success("Answer copied");
    }

    fn prepare_for_confirm(&mut self, origin: crate::surfaces::OpenOrigin, tx: &mut Tx) -> bool {
        self.prepare_open(crate::surfaces::Surface::Confirm, origin, tx)
    }

    fn show_confirm_overlay(&mut self, tx: &mut Tx) {
        self.engine.send(lointain_engine::Command::FocusUi);
        crate::sync_bar_overlay(self, false, tx);
        // Safe default: focus Cancel first so an accidental Enter never lets go or deletes.
        tx.focus_when_shown("confirm-cancel", false);
        tx.animated();
    }

    /// Safely cancels the active confirmation popup without changing anything.
    pub fn cancel_confirm(&mut self, tx: &mut Tx) -> bool {
        let Some(c) = self.confirm.take() else { return false };
        crate::sync_bar_overlay(self, false, tx);
        match c {
            SpaceConfirm::DeleteShelved { return_filter: Some(filter), .. } if !self.b.in_private() => {
                self.open_shelf(tx);
                if !filter.is_empty() {
                    self.bar.query = rune::TextEdit::new(&filter);
                    self.bar.query.focused = true;
                }
            }
            SpaceConfirm::Archive { return_focus, .. }
            | SpaceConfirm::DeleteShelved { return_focus, .. }
            | SpaceConfirm::DeleteSpace { return_focus, .. }
            | SpaceConfirm::EndPrivate { return_focus }
            | SpaceConfirm::SignOut { return_focus, .. }
            | SpaceConfirm::ForgetJars { return_focus, .. } => {
                if let Some(key) = return_focus {
                    self.restore_focus = Some((key.clone(), false));
                    tx.focus(key, false);
                } else {
                    self.keys_to_page(self.b.current().active.is_some());
                }
            }
            SpaceConfirm::Answer { .. } => self.keys_to_page(self.b.current().active.is_some()),
            // Nothing moved: the keys go back to the page on screen.
            SpaceConfirm::MoveBusy { .. } => {
                self.keys_to_page(self.b.current().active.is_some());
                // Cancelled: the moves that waited their turn still run.
            }
        }
        // Moves that waited their turn behind any confirmation run now.
        self.next_queued_move(tx);
        tx.animated();
        true
    }

    /// Quietly drops any open confirmation popup (e.g. on Private end or Space switch).
    pub fn dismiss_confirm_quiet(&mut self) {
        if self.confirm.take().is_some() {
            crate::sync_bar_overlay_no_tx(self);
        }
    }

    /// Executes the confirmed Space action via Lointain's existing dispatch paths.
    pub fn accept_confirm(&mut self, tx: &mut Tx) -> bool {
        let Some(c) = self.confirm.take() else { return false };
        crate::sync_bar_overlay(self, false, tx);
        match c {
            SpaceConfirm::Archive { space, .. } => {
                self.archive_space(space);
            }
            SpaceConfirm::DeleteShelved { item, return_filter, .. } => {
                if self.on_history_shelf() {
                    tx.focus_when_shown(crate::history::shelf::beside(self, item), tx.by_keys());
                }
                self.delete_from_shelf(item);
                if return_filter.is_some() {
                    self.open_shelf(tx);
                }
            }
            SpaceConfirm::MoveBusy { op, .. } => {
                self.run_move(op, tx);
            }
            SpaceConfirm::ForgetJars { jars, return_focus } => {
                let ids: Vec<u64> = jars.iter().map(|(_, j)| *j).collect();
                self.forget_jars(&ids);
                if let Some(key) = return_focus {
                    self.restore_focus = Some((key.clone(), false));
                    tx.focus(key, false);
                }
            }
            SpaceConfirm::SignOut { space, return_focus } => {
                self.clear_space_logins(space);
                // The keys go back where Cancel would put them, never to the next button down.
                if let Some(key) = return_focus {
                    self.restore_focus = Some((key.clone(), false));
                    tx.focus(key, false);
                }
            }
            SpaceConfirm::DeleteSpace { space, .. } => self.delete_confirmed_space(space),
            SpaceConfirm::EndPrivate { .. } => self.end_private(),
            SpaceConfirm::Answer { folder } => self.copy_answer(folder, tx),
        }
        // Moves that waited their turn behind any confirmation run now.
        self.next_queued_move(tx);
        tx.animated();
        true
    }
}

/// Keyboard handler while a compact confirmation popup is open.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.confirm.is_none() {
        return false;
    }
    match ev.key {
        Key::Escape => {
            s.cancel_confirm(tx);
            true
        }
        Key::Left => {
            tx.focus("confirm-cancel", true);
            true
        }
        Key::Right => {
            tx.focus("confirm-primary", true);
            true
        }
        Key::Tab => {
            if ev.mods.shift {
                tx.focus("confirm-cancel", true);
            } else {
                tx.focus("confirm-primary", true);
            }
            true
        }
        _ => false,
    }
}

/// Visual tokens for the compact confirmation popup in Air light and dark/Private Night modes.
#[derive(Clone, Copy, Debug)]
pub struct ConfirmPalette {
    pub scrim: Color,
    pub bg: Color,
    pub border: (f32, Color),
    pub tile_bg: Color,
    pub tile_danger_bg: Color,
    pub ink: Color,
    pub muted: Color,
    pub danger_ink: Color,
    pub shadow: Option<(f32, f32, Color)>,
}

pub fn palette(l: &Look) -> ConfirmPalette {
    ConfirmPalette {
        scrim: l.scrim,
        bg: l.glass(l.card),
        border: l.border_float,
        tile_bg: l.muted,
        tile_danger_bg: l.danger_fill,
        ink: l.foreground,
        muted: l.muted_foreground,
        danger_ink: l.danger_ink,
        shadow: l.shadow_dialog,
    }
}

/// Renders the compact centered confirmation popup over a soft backdrop scrim.
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    crate::motion::still(cx);
    let Some(confirm) = s.confirm.as_ref() else {
        return el().w_full().h_full();
    };
    if let SpaceConfirm::Answer { folder } = confirm {
        return crate::answer::view(s, cx, *folder);
    }
    let reduced_motion = cx.system_reduced_motion();
    cx.reduced_motion(reduced_motion);
    let l = if s.b.in_private() {
        crate::private::look(s)
    } else {
        Look::new(&s.theme, s.b.current().color(&s.theme))
    };
    let pal = palette(&l);
    let (win_w, _win_h) = cx.window_size();
    let resetting = matches!(confirm, SpaceConfirm::SignOut { .. });
    let card_w = (win_w - 32.0).clamp(280.0, if resetting { 460.0 } else { 398.0 });

    let paragraph = |body: String| text(body).key("confirm-body").font(l.font(Text::Body, 440.0)).color(pal.muted).wrap().w_full();
    let (title, body, primary_label, danger, space_name, space_dot) = match confirm {
        SpaceConfirm::Archive { space, .. } => {
            let Some(sp) = s.b.space(*space).filter(|sp| !sp.private) else {
                return el().w_full().h_full();
            };
            let (t, b) = let_go_copy(sp);
            (t, paragraph(b), "Let go", false, sp.name.clone(), color(sp.color(&s.theme)))
        }
        SpaceConfirm::DeleteShelved { item, .. } => {
            let Some(name) = s.shelf_name(*item) else {
                return el().w_full().h_full();
            };
            let kept_text = s.waits_with(*item).is_some();
            let ((t, b), dot) = match item {
                ShelfId::Space(id) => {
                    let arch = s.b.archived_space(*id).expect("named above");
                    (delete_archived_copy(arch), color(arch.color(&s.theme)))
                }
                ShelfId::Folder(id) => {
                    let a = s.b.archived_folders.iter().find(|a| a.id == *id).expect("named above");
                    let n = a.folder.tabs.len();
                    let items = if a.folder.section == Section::Kept { truthful_counts(n, 0, 0) } else { truthful_counts(0, n, 0) };
                    (delete_shelved_copy(&name, items, kept_text), pal.muted)
                }
                ShelfId::Tab(_) => (delete_shelved_copy(&name, None, kept_text), pal.muted),
            };
            (t, paragraph(b), "Delete permanently", true, name, dot)
        }
        SpaceConfirm::DeleteSpace { space, .. } => {
            let Some(sp) = s.b.space(*space).filter(|sp| !sp.private) else {
                return el().w_full().h_full();
            };
            let (t, b) = delete_space_copy(sp);
            (t, paragraph(b), "Delete permanently", true, sp.name.clone(), color(sp.color(&s.theme)))
        }
        SpaceConfirm::EndPrivate { .. } => {
            let Some(sp) = s.b.private_space().and_then(|id| s.b.space(id)) else {
                return el().w_full().h_full();
            };
            let (t, b) = end_private_copy(sp);
            (t, paragraph(b), "End private browsing", true, sp.name.clone(), l.private)
        }
        SpaceConfirm::SignOut { space, .. } => {
            let Some(sp) = s.b.space(*space).filter(|sp| !sp.private) else {
                return el().w_full().h_full();
            };
            let title = format!("Reset {}’s logins and site data?", sp.name);
            (title, reset_body(sp, &l, &pal), "Reset", true, sp.name.clone(), color(sp.color(&s.theme)))
        }
        SpaceConfirm::MoveBusy { title, why, dst, others, .. } => {
            let (t, b) = move_busy_copy(title, why, dst, *others);
            let (name, dot) = s.b.spaces.iter().find(|sp| &sp.name == dst).map(|sp| (sp.name.clone(), color(sp.color(&s.theme)))).unwrap_or((dst.clone(), pal.muted));
            (t, paragraph(b), "Move and reload", false, name, dot)
        }
        SpaceConfirm::ForgetJars { jars, .. } => {
            let (t, b) = forget_jars_copy(jars);
            (t, paragraph(b), "Forget", true, "Unused logins".to_string(), pal.muted)
        }
        SpaceConfirm::Answer { .. } => return el().w_full().h_full(),
    };

    let primary_label = if resetting { format!("Reset {space_name}") } else { primary_label.to_owned() };
    let tile_icon = match confirm {
        SpaceConfirm::SignOut { .. } | SpaceConfirm::ForgetJars { .. } => &icons::COOKIE,
        SpaceConfirm::MoveBusy { .. } => &icons::MOVE_SPACE,
        SpaceConfirm::EndPrivate { .. } => &icons::MASK,
        _ if danger => &icons::TRASH,
        _ => &icons::ARCHIVE,
    };
    let cancel = Button::new(&l, "Cancel").press(|s: &mut State, tx: &mut Tx| _ = s.cancel_confirm(tx)).key("confirm-cancel").tab_always(true);
    let primary = Button::new(&l, primary_label).primary();
    let primary = if danger { primary.danger() } else { primary }
        .press(|s: &mut State, tx: &mut Tx| _ = s.accept_confirm(tx))
        .key("confirm-primary")
        .tab_always(true)
        .max_w(card_w - 130.0);
    // Reduced motion is the window's own setting here (`cx.reduced_motion` above).
    Dialog::new(&l, "confirm", title)
        .width(card_w)
        .icon(tile_icon)
        .danger(danger)
        .tag(Badge::new(&l, space_name).dot(space_dot).large(true).view().max_w(card_w - 90.0))
        .body(body)
        .actions([cancel, primary])
        .over(|s: &mut State, tx: &mut Tx| _ = s.cancel_confirm(tx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::wcag::{blend, wcag_contrast};

    #[test]
    fn every_button_reads_on_a_dialog_in_air_and_private_night() {
        use lointain_ui::button::{Variant, colors};
        let air = lointain_core::theme::Theme::default_theme();
        for (label, theme) in [("air", &air), ("private night", &crate::private::night(&air))] {
            let l = Look::new(theme, theme.space_color(0));
            let card = blend(palette(&l).bg, l.background);
            for variant in [Variant::Primary, Variant::Secondary, Variant::Quiet] {
                for danger in [false, true] {
                    let c = colors(&l, variant, danger);
                    for (state, fill) in [("at rest", c.fill), ("pointed at", c.hover)] {
                        let ratio = wcag_contrast(c.ink, blend(fill, card));
                        assert!(ratio >= 4.5, "{label}, {variant:?}, danger {danger}, {state}: {ratio:.2}");
                    }
                }
            }
        }
    }

    #[test]
    fn truthful_counts_formats_singular_plural_and_empty() {
        assert_eq!(truthful_counts(0, 0, 0), None);
        assert_eq!(truthful_counts(1, 0, 0).as_deref(), Some("1 kept link"));
        assert_eq!(truthful_counts(12, 3, 0).as_deref(), Some("12 kept links and 3 tabs"));
        assert_eq!(truthful_counts(1, 1, 1).as_deref(), Some("1 kept link, 1 tab and 1 folder"));
        assert_eq!(truthful_counts(0, 3, 2).as_deref(), Some("3 tabs and 2 folders"));
    }

    #[test]
    fn close_undo_notes_match_single_bulk_and_kept_semantics() {
        assert_eq!(single_close_undo_note(false), "Tab closed");
        assert_eq!(single_close_undo_note(true), "Tab closed · Link kept");
        assert_eq!(bulk_close_undo_note(1, false), "Tab closed");
        assert_eq!(bulk_close_undo_note(1, true), "Tab closed · Link kept");
        assert_eq!(bulk_close_undo_note(3, false), "3 tabs closed");
        assert_eq!(bulk_close_undo_note(3, true), "3 tabs closed · Links kept");
    }
}
