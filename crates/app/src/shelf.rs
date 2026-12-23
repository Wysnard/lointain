//! Closed tabs and how they come back (⇧⌘T): what the app keeps of each
//! ([`ClosedTab`](lointain_core::shelf::ClosedTab)), and which live page, if one still waits
//! (`held.rs`), goes back to which tab.

use lointain_core::shelf::{ClosedTab, MAX_CLOSED};
use lointain_core::{ArchiveId, SpaceId, Tab, TabId, TabKind, session};
use lointain_engine::TabKey;

use crate::drag::{ClosedTabRestore, UndoKind};
use crate::state::State;

impl State {
    /// Where tab `id` sits: pinned, kept or regular.
    pub(crate) fn kind_of(&self, id: TabId) -> Option<TabKind> {
        self.b.tab(id).and_then(|t| self.b.space(t.space)).and_then(|s| s.tab_kind(id))
    }

    /// Remembers a tab that just closed, for ⇧⌘T: `kind` is where it sat, `page` its live page if
    /// one was kept. With `row_stays`, only its page closed and its link is still there: that is
    /// worth remembering only while the page waits.
    pub(crate) fn note_closed(&mut self, tab: &Tab, kind: TabKind, row_stays: bool, page: Option<TabKey>) {
        if row_stays && page.is_none() {
            return;
        }
        self.closed_seq += 1;
        self.closed.push(ClosedTab {
            id: self.closed_seq,
            space_name: self.b.space(tab.space).map(|s| s.name.clone()).unwrap_or_default(),
            tab: tab.clone(),
            kind,
            row_stays,
            closed_at: session::unix_now_secs(),
            order: self.b.next_id(),
            offer: self.held.next_offer(),
            page,
            with_space: None,
        });
        let over = self.closed.len().saturating_sub(MAX_CLOSED);
        self.closed.drain(..over);
    }

    /// Space `id` went to the shelf as `archive`: the tabs closed in it before wait with it.
    pub(crate) fn closed_wait_with_space(&mut self, id: SpaceId, archive: ArchiveId) {
        for c in self.closed.iter_mut().filter(|c| c.tab.space == id) {
            c.with_space = Some(archive);
        }
    }

    /// The Space `archive` came back as `id`, and the tabs closed in it with it.
    pub(crate) fn closed_back_with_space(&mut self, archive: ArchiveId, id: SpaceId) {
        for c in self.closed.iter_mut().filter(|c| c.with_space == Some(archive)) {
            c.with_space = None;
            c.tab.space = id;
        }
    }

    /// ⇧⌘T: the last tab closed comes back. Not one whose Space was let go since: it comes back
    /// with its Space.
    pub fn reopen(&mut self) {
        if let Some(i) = self.closed.iter().rposition(|c| c.with_space.is_none()) {
            self.reopen_closed(i);
        }
    }

    /// Brings back the `i`th closed tab, with its live page when one waits.
    pub(crate) fn reopen_closed(&mut self, i: usize) {
        let c = self.closed.remove(i);
        self.landed = None;
        self.undo_no_longer_covers(&c);
        if c.row_stays && self.b.tab(c.tab.id).is_some() {
            self.give_link_its_page(c.tab.id, c.page);
            self.select(c.tab.id);
            crate::spaces_footer::reveal_active(self);
            return;
        }
        // Back where it was closed. A normal page whose space is gone comes back in a
        // normal space, never in the private one (private pages leave this list as
        // private browsing ends, so they always find theirs).
        let home = Some(c.tab.space).filter(|s| self.b.space(*s).is_some()).or_else(|| {
            if self.b.in_private() { self.b.private_return.or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id)) } else { None }
        });
        if let Some(home) = home {
            let _ = self.b.switch_space(home);
            crate::spaces_footer::reveal_active(self);
        }
        self.reopen_with(c.page);
        let id = self.open_new_tab(&c.tab.url);
        self.end_reopening();
        // A link removed from its Space is a link again.
        if let Some(id) = id {
            let kept = match c.kind {
                TabKind::Pinned => self.b.pin(id).is_ok(),
                TabKind::Kept => self.b.keep_tab(id).is_ok(),
                TabKind::Regular => false,
            };
            if let Some(t) = self.b.tab_mut(id).filter(|_| kept) {
                t.saved_url = c.tab.saved_url;
                t.saved_title = c.tab.saved_title;
            }
        }
    }

    /// The Undo on offer no longer brings back `c`, which came back another way.
    fn undo_no_longer_covers(&mut self, c: &ClosedTab) {
        if c.offer != self.held.offer() {
            return;
        }
        let Some(UndoKind::BulkCloseTabs { entries, .. }) = self.undo.as_mut().map(|u| &mut u.kind) else { return };
        entries.retain(|e| match e {
            ClosedTabRestore::Removed { tab, .. } => tab.id != c.tab.id,
            ClosedTabRestore::KeptClosed { id, .. } => *id != c.tab.id,
        });
        if entries.is_empty() {
            self.undo = None;
            self.toast.clear_source(lointain_core::toast::ToastSource::MoveTab);
        }
    }
}
