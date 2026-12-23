//! Pages kept behind Undo: closing a tab is immediate, and a page holding something the person
//! typed is not lost with it.
//!
//! Every close that offers Undo (a tab, several tabs, a folder, an archived Space) hands its live
//! pages to [`State::hold_or_close`] instead of closing them. Chromium keeps each one off screen
//! and silent, under a key of its own (`Command::HoldTab`), and asks it whether it is busy
//! (`site_cdp::PLAYING_JS`). A page that holds nothing goes at once, so an ordinary close costs
//! one question and keeps no memory. One with typed text, a "Leave site?" guard or a running
//! download stays for as long as its Undo can run, and Undo gives the tab that same page back.
//!
//! What ends the wait, all in [`State::reap_held`] (once a frame, nothing to do while none is
//! kept): the Undo toast went (its time was up, it was dismissed, another notice took its place),
//! or the Undo cannot run any more. A newer Undo ends the earlier one's at once
//! ([`State::claim_held`]). Ending private browsing and dropping a Space's logins do not wait.
//!
//! Not kept: a page using the camera or the microphone (the person closed the call: it ends), and
//! one that only plays sound or video. Neither is text inside another site's frame, which the
//! question cannot see.

use lointain_core::{JarId, SpaceId, Tab, TabId};
use lointain_engine::{Command, Event, HELD_BASE, TabKey};

use crate::state::{Nav, State};

/// One closed tab's page, waiting behind Undo.
pub struct Held {
    /// The page's key at Chromium.
    key: TabKey,
    /// The tab it was closed from, and its place among the pages closed with it: a folder or a
    /// Space comes back with new tab ids, in the same order.
    pub tab: TabId,
    slot: usize,
    space: SpaceId,
    /// Where the tab was when it closed.
    closed_url: String,
    /// The cookie jar the page lives in (`None`: the private session's).
    jar: Option<JarId>,
    /// Closed since the last Undo was offered: the next one is its own.
    fresh: bool,
    /// What the page said it is busy with, before its final answer.
    why: String,
    // What the sidebar knows of the page, kept current while it waits.
    url: String,
    title: String,
    loading: bool,
    nav: Option<Nav>,
    secure: Option<bool>,
    zoom: Option<crate::zoom::ZoomLevel>,
    icon: Option<rune::Pixels>,
    icon_origin: Option<String>,
    sound: crate::audio::TabSound,
}

#[derive(Default)]
pub struct HeldPages {
    pages: Vec<Held>,
    /// How many pages were ever held: each gets a key no other had.
    seq: u64,
    /// The page the tab being reopened (⇧⌘T) takes over instead of loading its address.
    reopening: Option<Held>,
}

impl HeldPages {
    /// The tabs whose pages wait behind Undo (tests and the live checks).
    pub fn tabs(&self) -> Vec<TabId> {
        self.pages.iter().map(|h| h.tab).collect()
    }

    /// A reopened tab is about to take over a kept page.
    pub(crate) fn reopening(&self) -> bool {
        self.reopening.is_some()
    }
}

/// The page an event is about, when it says something a kept page's record follows (or must keep
/// away from the tabs).
fn page_of(e: &Event) -> Option<TabKey> {
    use Event as E;
    match e {
        E::Url(k, _) | E::Title(k, _) | E::Favicon(k, _) | E::FaviconRgba(k, ..) | E::PageFocused(k) => Some(*k),
        E::LoadFailed(k, _) | E::Crashed(k) | E::Loaded(k) | E::Closed(k) => Some(*k),
        E::OpenTab { from, .. } | E::LinkPreview { from, .. } => Some(*from),
        E::Loading { tab, .. } | E::Busy { tab, .. } | E::BusyReason { tab, .. } | E::Audio { tab, .. } | E::Zoom { tab, .. } => Some(*tab),
        E::LoadFailedDetail { tab, .. } | E::CrashedDetail { tab, .. } | E::LinkStatus { tab, .. } | E::Found { tab, .. } => Some(*tab),
        _ => None,
    }
}

impl State {
    /// Closes the page of `before`, a tab the model just closed with Undo on offer: kept behind
    /// Undo when it is live, until it says whether it holds anything. `slot`: its place among the
    /// pages closed together. Call before what the app knows of the tab is forgotten.
    pub(crate) fn hold_or_close(&mut self, before: &Tab, slot: usize) {
        let id = before.id;
        let had_page = self.created.remove(&id);
        // The last private page takes the session with it: nothing of it may wait.
        let session_over = self.b.space(before.space).is_some_and(|s| s.private && s.is_empty());
        let broken = self.failed.contains(&id) || self.recovery.contains_key(&id);
        if !had_page || session_over || broken {
            self.engine.send(Command::CloseTab(id.0));
            return;
        }
        self.held.seq += 1;
        let key = HELD_BASE + self.held.seq;
        self.engine.send(Command::HoldTab { tab: id.0, hold: key, req: self.held.seq });
        self.held.pages.push(Held {
            key,
            tab: id,
            slot,
            space: before.space,
            closed_url: before.url.clone(),
            jar: self.page_jars.remove(&id).unwrap_or_else(|| self.b.space_jar(before.space)),
            fresh: true,
            why: String::new(),
            url: before.url.clone(),
            title: before.title.clone(),
            loading: before.loading,
            nav: self.nav.get(&id).copied(),
            secure: self.secure.get(&id).copied(),
            zoom: self.zoom.get(&id).copied(),
            icon: self.favicons.get(&id).cloned(),
            icon_origin: self.favicon_origin.get(&id).cloned(),
            sound: self.audio.sound_of(id),
        });
    }

    fn let_held_go(&mut self, h: Held) {
        self.engine.send(Command::CloseTab(h.key));
    }

    /// Lets go the kept pages `which` picks.
    fn release_held_if(&mut self, which: impl Fn(&Held) -> bool) {
        let (go, stay) = std::mem::take(&mut self.held.pages).into_iter().partition(which);
        self.held.pages = stay;
        for h in go {
            self.let_held_go(h);
        }
    }

    /// Takes the kept pages out of the way of a step whose Undo is not the window's.
    pub(crate) fn set_held_aside(&mut self) -> Vec<Held> {
        std::mem::take(&mut self.held.pages)
    }

    /// Puts back what [`State::set_held_aside`] took; pages the step kept meanwhile go.
    pub(crate) fn put_held_back(&mut self, pages: Vec<Held>) {
        self.release_held();
        self.held.pages = pages;
    }

    /// Lets every kept page go now.
    pub(crate) fn release_held(&mut self) {
        self.release_held_if(|_| true);
    }

    /// Lets the pages kept in `jar` go: its logins are about to be deleted.
    pub(crate) fn release_held_in(&mut self, jar: JarId) {
        self.release_held_if(|h| h.jar == Some(jar));
    }

    /// An Undo was just offered: the pages closed for it wait with it, and those of the Undo it
    /// replaces go.
    pub(crate) fn claim_held(&mut self) {
        self.release_held_if(|h| !h.fresh);
        for h in &mut self.held.pages {
            h.fresh = false;
        }
    }

    /// Lets kept pages go once their Undo cannot run any more. Called every frame.
    pub(crate) fn reap_held(&mut self) {
        if self.held.pages.is_empty() {
            return;
        }
        if self.toast.offers_undo() && self.can_undo_move() {
            // A page closed with no Undo of its own is nobody's.
            self.release_held_if(|h| h.fresh);
        } else {
            self.release_held();
        }
    }

    /// Undo put the closed tabs back: gives each its page. `ids`: the tabs in the order their
    /// pages were closed, when they came back under new ids. Pages no tab takes go.
    pub(crate) fn bring_back_held(&mut self, ids: Option<&[TabId]>) {
        for h in std::mem::take(&mut self.held.pages) {
            let id = match ids {
                Some(ids) => ids.get(h.slot).copied().filter(|id| self.b.tab(*id).is_some_and(|t| t.url == h.closed_url)),
                None => Some(h.tab),
            };
            let fits = |id: &TabId| self.b.tab(*id).is_some_and(|t| t.open) && self.b.tab_jar(*id) == h.jar;
            match id.filter(fits) {
                Some(id) => self.give_page(h, id),
                None => self.let_held_go(h),
            }
        }
    }

    /// Makes the kept page `h` tab `id`'s page, as it was.
    fn give_page(&mut self, h: Held, id: TabId) {
        // A kept link opened again meanwhile has a new page: the one with the text replaces it.
        crate::sleep::let_page_go(self, id);
        self.engine.send(Command::PromoteTab { from: h.key, to: id.0 });
        self.created.insert(id);
        self.page_jars.insert(id, h.jar);
        if let Some(t) = self.b.tab_mut(id) {
            t.url = h.url;
            t.title = h.title;
            t.loading = h.loading;
        }
        self.nav.extend(h.nav.map(|n| (id, n)));
        self.secure.extend(h.secure.map(|s| (id, s)));
        self.zoom.extend(h.zoom.map(|z| (id, z)));
        self.favicons.extend(h.icon.map(|i| (id, i)));
        self.favicon_origin.extend(h.icon_origin.map(|o| (id, o)));
        self.sleep.woke(id);
        self.audio.restore_sound(id, h.sound);
        self.sync_tab_audio_mute(id);
        if crate::sleep::in_view(self).contains(&Some(id)) {
            self.shown = None;
        }
    }

    /// ⇧⌘T reopens `url`, closed in `space`: when that tab's page still waits behind Undo, the
    /// tab about to open takes it over, and the Undo no longer brings the tab back a second time.
    pub(crate) fn reopen_with_held(&mut self, space: SpaceId, url: &str) {
        let Some(i) = self.held.pages.iter().rposition(|h| h.space == space && h.closed_url == url) else { return };
        let h = self.held.pages.remove(i);
        if let Some(crate::drag::UndoKind::BulkCloseTabs { entries, .. }) = self.undo.as_mut().map(|u| &mut u.kind) {
            entries.retain(|e| !matches!(e, crate::drag::ClosedTabRestore::Removed { tab, .. } if tab.id == h.tab));
            if entries.is_empty() {
                self.undo = None;
                self.toast.clear_source(lointain_core::toast::ToastSource::MoveTab);
            }
        }
        self.held.reopening = Some(h);
    }

    /// Gives the tab being reopened its kept page. False when there is none for it.
    pub(crate) fn take_reopened_page(&mut self, id: TabId) -> bool {
        match self.held.reopening.take() {
            Some(h) if h.jar == self.b.tab_jar(id) => {
                self.give_page(h, id);
                true
            }
            Some(h) => {
                self.let_held_go(h);
                false
            }
            None => false,
        }
    }

    /// The reopened tab was made (or was not): a page it did not take goes.
    pub(crate) fn end_reopening(&mut self) {
        if let Some(h) = self.held.reopening.take() {
            self.let_held_go(h);
        }
    }

    /// News of a kept page. True when `e` was one's: no tab of the sidebar is concerned.
    pub(crate) fn on_held_event(&mut self, e: &Event) -> bool {
        let Some(key) = page_of(e).filter(|k| lointain_engine::is_held_key(*k)) else { return false };
        // A page let go already still reports its end.
        let Some(i) = self.held.pages.iter().position(|h| h.key == key) else { return true };
        let h = &mut self.held.pages[i];
        match e {
            Event::Url(_, u) => h.url = lointain_core::url::strip_pdf_navpanes(u),
            Event::Title(_, t) => h.title = t.clone(),
            Event::Loading { loading, back, forward, secure, .. } => {
                h.loading = *loading;
                h.nav = Some(Nav { back: *back, forward: *forward });
                h.secure = Some(*secure);
            }
            Event::Zoom { percent, can_in, can_out, .. } => h.zoom = Some(crate::zoom::ZoomLevel { percent: *percent, can_in: *can_in, can_out: *can_out }),
            Event::Audio { playing, .. } => h.sound.playing = *playing,
            Event::BusyReason { why, .. } => h.why = why.clone(),
            // No reason: the page could not be asked, or answered with an error. It stays.
            Event::Busy { busy, .. } if !*busy || matches!(h.why.as_str(), "playing" | "in a call") => {
                let h = self.held.pages.remove(i);
                self.let_held_go(h);
            }
            Event::Crashed(_) | Event::LoadFailed(..) => {
                let h = self.held.pages.remove(i);
                self.let_held_go(h);
            }
            // It closed itself: Undo opens the tab's address again.
            Event::Closed(_) => {
                let h = self.held.pages.remove(i);
                self.let_held_go(h);
            }
            _ => {}
        }
        true
    }
}
