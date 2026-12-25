//! The shelf on the app's side: its rows in the bar, restoring and deleting from it, and closed
//! tabs, which wait there too: what the app keeps of each
//! ([`ClosedTab`](lointain_core::shelf::ClosedTab)), how ⇧⌘T brings the last one back, and which
//! live page, if one still waits (`held.rs`), goes back to which tab.

use lointain_core::scope::{BarScope, CommandScope, FollowupItem};
use lointain_core::shelf::{self, ClosedTab, MAX_CLOSED, ShelfId};
use lointain_core::{ArchiveId, SpaceId, Tab, TabId, TabKind, session};
use lointain_engine::TabKey;

use crate::drag::{ClosedTabRestore, UndoKind};
use crate::state::State;

/// How often a browser left open looks at what has been on the shelf too long, in seconds.
const CHECK_EVERY: f64 = 3_600.0;
/// `[shelf] keep_days` was changed: it counts once it has stood this long, so the numbers passed on
/// the way to it (3, on the way to 30) delete nothing.
const SETTLE: f64 = 600.0;
/// The shelf is open, or an Undo is on offer: look again after this.
const BUSY: f64 = 60.0;

/// When the shelf is looked at next, on the app clock.
#[derive(Default)]
pub struct ShelfTime {
    next: f64,
    /// `[shelf] keep_days` at the last look.
    days: Option<u32>,
}

/// Deletes what has been on the shelf longer than `[shelf] keep_days`, at start and then once an
/// hour: one comparison on every other frame, and no wake while the shelf is empty.
pub fn poll(s: &mut State, clock: f64, tx: &mut rune::Tx) {
    if clock < s.shelf_time.next || (s.b.archived.is_empty() && s.b.archived_folders.is_empty()) {
        return;
    }
    let wait = s.check_shelf();
    s.shelf_time.next = clock + wait;
    // A hair late, so the frame this wakes finds the time come.
    tx.wake_after(std::time::Duration::from_secs_f64(wait + 0.05));
}

impl State {
    /// Deletes what is past its time, as deleting it from the shelf by hand would, without a word.
    /// Returns the seconds until the next look.
    fn check_shelf(&mut self) -> f64 {
        // A Space's cookies are Chromium's to delete: not before it runs.
        if self.sleep.starting && !self.engine_live {
            return 1.0;
        }
        let (now, _) = crate::history::now_and_today(self.history_ui.fixed_clock);
        self.dirty |= self.b.start_shelf_time(now);
        let days = self.config.shelf.keep_days;
        if self.shelf_time.days.replace(days).is_some_and(|before| before != days) {
            return SETTLE;
        }
        let past = self.b.past_their_time(days, now);
        if past.is_empty() {
            return CHECK_EVERY;
        }
        // Never from under the person's eyes, nor while an Undo could want it back.
        if self.on_shelf() || self.confirm.is_some() || self.toast.offers_undo() {
            return BUSY;
        }
        for id in &past {
            match *id {
                ShelfId::Space(a) => drop(self.forget_archived_space(a)),
                ShelfId::Folder(a) => drop(self.forget_let_go_folder(a)),
                ShelfId::Tab(_) => {}
            }
        }
        eprintln!("lointain: {} deleted from the shelf after {days} days ([shelf] keep_days)", past.len());
        CHECK_EVERY
    }

    /// The bar's rows for what is on the shelf, newest first.
    pub fn shelf_rows(&self, filter: &str) -> Vec<FollowupItem> {
        let (now, _) = crate::history::now_and_today(self.history_ui.fixed_clock);
        shelf::rows(&self.b, &self.closed, &|id| self.waits_with(id), now, filter)
    }

    /// The bar is open on the shelf.
    pub(crate) fn on_shelf(&self) -> bool {
        self.bar.open && self.bar.scope == Some(BarScope::Command(CommandScope::Shelf))
    }

    /// What still waits with `id` and would come back with it: "Text kept for now".
    pub(crate) fn waits_with(&self, id: ShelfId) -> Option<&'static str> {
        // A page only goes back to its own cookie jar: a folder or a tab whose Space is gone opens
        // elsewhere, at its address.
        let home = |sp: SpaceId| self.b.space(sp).is_some();
        match id {
            ShelfId::Space(a) => self.held.note(|h| h.shelf() == Some(a)),
            ShelfId::Folder(a) if self.b.archived_folders.iter().any(|x| x.id == a && home(x.space)) => self.held.note(|h| h.shelf() == Some(a)),
            ShelfId::Folder(_) => None,
            ShelfId::Tab(n) => {
                let c = self.closed.iter().find(|c| c.id == n && home(c.tab.space))?;
                self.held.note(|h| Some(h.key()) == c.page)
            }
        }
    }

    /// Return on a shelf row: a folder or a Space comes back whole, a closed tab reopens.
    pub fn restore_from_shelf(&mut self, id: ShelfId) {
        match id {
            ShelfId::Space(a) => self.restore_archived_space(a),
            ShelfId::Folder(a) => self.restore_archived_folder(a),
            ShelfId::Tab(n) => {
                if let Some(i) = self.closed.iter().position(|c| c.id == n) {
                    self.reopen_closed(i);
                }
            }
        }
    }

    /// Deletes something from the shelf for good (its dialog said yes). A page still waiting with
    /// it goes at once. False when it is not there any more.
    pub fn delete_from_shelf(&mut self, id: ShelfId) -> bool {
        match id {
            ShelfId::Space(a) => self.delete_archived_space(a),
            ShelfId::Folder(a) => self.delete_let_go_folder(a),
            ShelfId::Tab(n) => {
                let Some(i) = self.closed.iter().position(|c| c.id == n) else { return false };
                let c = self.closed.remove(i);
                self.undo_no_longer_covers(&c);
                self.release_held_page(c.page);
                self.notify(format!("Deleted “{}” for good", c.tab.label()));
                true
            }
        }
    }

    /// The name of something on the shelf, while it is there.
    pub(crate) fn shelf_name(&self, id: ShelfId) -> Option<String> {
        match id {
            ShelfId::Space(a) => self.b.archived_space(a).map(|x| x.name.clone()),
            ShelfId::Folder(a) => self.b.archived_folders.iter().find(|x| x.id == a).map(|x| x.folder.name.clone()),
            ShelfId::Tab(n) => self.closed.iter().find(|c| c.id == n).map(|c| c.tab.label()),
        }
    }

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
        for (fid, chat) in crate::agent_task::restored(&self.b).chats {
            if chat.space == id { self.tasks.chats.insert(fid, chat); }
        }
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
        let id = if c.tab.url == "lointain://agent" {
            let fid = self.tasks.chats.iter().find(|(_, chat)| chat.tab == c.tab.id).map(|(&fid,_)| fid);
            fid.and_then(|fid| {
                let id = self.b.new_tab(self.b.active_space, &c.tab.url).ok()?;
                let tab = self.b.tab_mut(id)?;
                tab.title.clone_from(&c.tab.title);
                tab.loading = false;
                self.tasks.chats.get_mut(&fid)?.tab = id;
                self.b.task_mut(fid)?.conversation = Some(id);
                self.select(id);
                Some(id)
            })
        } else { self.open_new_tab(&c.tab.url) };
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
