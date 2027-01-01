//! Closed tabs' pages that still hold something the person typed. Closing a tab is immediate, and
//! what was typed in its page is not lost with it.
//!
//! Every close (a tab, several tabs, a folder, a Space let go) hands its live pages to
//! [`State::hold_or_close`] instead of closing them. Chromium keeps each one off screen and
//! silent, under a key of its own (`Command::HoldTab`), and asks it whether it is busy
//! (`site_cdp::PLAYING_JS`). A page that holds nothing goes at once, so an ordinary close costs
//! one question and keeps no memory. One with typed text, a "Leave site?" guard or a running
//! download stays, frozen unless a download needs it running, and whatever brings its tab back gives
//! the tab that same page: Undo, ⇧⌘T, or the shelf.
//!
//! A page stays while something can bring it back: the Undo on offer, a closed tab's entry
//! ([`ClosedTab::page`](lointain_core::shelf::ClosedTab)), or the folder or Space it belongs to on
//! the shelf. Each names the page itself, so two closed tabs with one address never swap pages.
//! [`State::reap_held`] (once a frame, nothing to do while none is kept) lets the others go, and
//! those past [`HELD_FOR`] or [`HELD_MAX`]. No notice, and no other close, ends the wait.
//!
//! What does not wait: private browsing ending, a Space's logins reset or dropped, a deletion from
//! the shelf, and quitting.
//!
//! Not kept: a page using the camera or the microphone, even with typed text. The call ends when
//! the person closes it, and only the page going ends it: Chromium offers no way to take the
//! camera, the microphone and the connection from one page and leave the rest of it alive. Nor is
//! a page that only plays sound or video kept, and text inside another site's frame is not seen.

use lointain_core::{ArchiveId, JarId, Tab, TabId};
use lointain_engine::{Command, Event, HELD_BASE, TabKey};

use crate::state::{Nav, State};

/// How long a closed tab's page waits, in seconds: long enough to miss it, short enough that what
/// it costs is brief. A page costs 32 to 40 MiB in its own process (measured 2026-12-23 with five
/// waiting pages, each a site of its own: a bare form, and the memory audit's page of 120 cards and
/// a canvas), more for a large web app, and no processor time, as it is frozen.
pub const HELD_FOR: f64 = 600.0;
/// How many pages wait at most, those of the Undo on offer aside: the last ones closed. Five cost
/// about 200 MiB, as much as the five live tabs `[tabs] max_awake = 5` would leave, on the memory
/// audit's 1,450 MiB for twenty open tabs.
pub const HELD_MAX: usize = 5;
/// A page that has not said whether it is busy counts toward [`HELD_MAX`] after this many seconds.
const ANSWER_GRACE: f64 = 5.0;

/// One closed tab's page, waiting for its tab to come back.
pub struct Held {
    /// The page's key at Chromium.
    key: TabKey,
    /// The tab it was closed from, and its place among the pages closed with it: a folder or a
    /// Space comes back with new tab ids, in the same order.
    pub tab: TabId,
    slot: usize,
    /// Where the tab was when it closed.
    closed_url: String,
    /// The cookie jar the page lives in (`None`: the private session's).
    jar: Option<JarId>,
    /// The Undo it was closed with.
    offer: u64,
    /// The folder or Space on the shelf it belongs to.
    shelf: Option<ArchiveId>,
    /// When it was closed, on the app clock (`None` until the next frame).
    since: Option<f64>,
    /// It said it is busy.
    busy: bool,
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

impl Held {
    pub(crate) fn key(&self) -> TabKey {
        self.key
    }

    pub(crate) fn shelf(&self) -> Option<ArchiveId> {
        self.shelf
    }
}

pub struct HeldPages {
    /// In the order they were closed.
    pages: Vec<Held>,
    /// How many pages were ever held: each gets a key no other had.
    seq: u64,
    /// The Undo on offer (0: none), and the one the next offer gets: what closes until then is its.
    offer: u64,
    next: u64,
    /// The page the tab being reopened takes over instead of loading its address.
    reopening: Option<Held>,
}

impl Default for HeldPages {
    fn default() -> Self {
        HeldPages { pages: vec![], seq: 0, offer: 0, next: 1, reopening: None }
    }
}

impl HeldPages {
    pub fn len(&self) -> usize {
        self.pages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// The tabs whose pages wait (tests and the live checks).
    pub fn tabs(&self) -> Vec<TabId> {
        self.pages.iter().map(|h| h.tab).collect()
    }

    /// What the shelf says of a row while one of the pages `which` picks waits with it. Only of a
    /// page that said it holds something: the others are about to go.
    pub(crate) fn note(&self, which: impl Fn(&Held) -> bool) -> Option<&'static str> {
        let mut held = self.pages.iter().filter(|h| h.busy && which(h)).peekable();
        held.peek()?;
        Some(if held.any(|h| h.why == "typing") { "Text kept for now" } else { "Page kept for now" })
    }

    /// A reopened tab is about to take over a kept page.
    pub(crate) fn reopening(&self) -> bool {
        self.reopening.is_some()
    }

    /// The Undo what closes now belongs to.
    pub(crate) fn next_offer(&self) -> u64 {
        self.next
    }

    /// What closed until now belongs to no Undo offered later.
    pub(crate) fn seal(&mut self) {
        self.next += 1;
    }

    /// The Undo on offer, for a step that must leave it as it was.
    pub(crate) fn offer(&self) -> u64 {
        self.offer
    }

    pub(crate) fn set_offer(&mut self, offer: u64) {
        self.offer = offer;
    }

    /// The pages closed just now left with the folder or Space `id`, which waits on the shelf.
    pub(crate) fn went_with(&mut self, id: ArchiveId) {
        for h in self.pages.iter_mut().filter(|h| h.offer == self.next) {
            h.shelf = Some(id);
        }
    }

    fn take(&mut self, key: Option<TabKey>) -> Option<Held> {
        let i = self.pages.iter().position(|h| Some(h.key) == key)?;
        Some(self.pages.remove(i))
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
    /// Closes the page of `before`, a tab the model just closed: kept when it is live, until it
    /// says whether it holds anything. `slot`: its place among the pages closed together. Returns
    /// the kept page's key, for whatever can bring the tab back. Call before what the app knows of
    /// the tab is forgotten.
    pub(crate) fn hold_or_close(&mut self, before: &Tab, slot: usize) -> Option<TabKey> {
        let id = before.id;
        // Atomically take the live page record (clearing all 9 page-lifetime fields including
        // recovery, pending, zoom, secure, nav, transient_download, and hint_questions).
        let Some(page) = self.pages.take_live(id) else {
            self.engine.send(Command::CloseTab(id.0));
            return None;
        };
        let had_find = self.find.tab == Some(id);
        self.link_status.clear_tab(id);
        crate::find::on_page_gone(self, id);
        // The last private page takes the session with it: nothing of it may wait.
        let session_over = self.b.space(before.space).is_some_and(|s| s.private && s.is_empty());
        let broken = page.meta.recovery.is_some();
        if session_over || broken {
            self.engine.send(Command::CloseTab(id.0));
            return None;
        }
        if had_find {
            self.engine.send(Command::StopFinding(id.0));
        }
        self.held.seq += 1;
        let key = HELD_BASE + self.held.seq;
        self.engine.send(Command::HoldTab { tab: id.0, hold: key, req: self.held.seq });
        self.held.pages.push(Held {
            key,
            tab: id,
            slot,
            closed_url: before.url.clone(),
            jar: page.jar,
            offer: self.held.next,
            shelf: None,
            since: None,
            busy: false,
            why: String::new(),
            url: before.url.clone(),
            title: before.title.clone(),
            loading: before.loading,
            nav: page.meta.nav,
            secure: page.meta.secure,
            zoom: page.meta.zoom,
            icon: self.favicons.get(&id).cloned(),
            icon_origin: self.favicon_origin.get(&id).cloned(),
            sound: self.audio.sound_of(id),
        });
        Some(key)
    }

    /// Lets a kept page go, and what named it know: a link still in the sidebar has nothing left
    /// to bring back.
    fn let_held_go(&mut self, h: Held) {
        self.engine.send(Command::CloseTab(h.key));
        self.closed.retain_mut(|c| {
            if c.page == Some(h.key) {
                c.page = None;
            }
            c.page.is_some() || !c.row_stays
        });
    }

    /// Lets go the kept pages `which` picks.
    fn release_held_if(&mut self, which: impl Fn(&Held) -> bool) {
        let (go, stay) = std::mem::take(&mut self.held.pages).into_iter().partition(which);
        self.held.pages = stay;
        for h in go {
            self.let_held_go(h);
        }
    }

    /// Lets the private session's kept pages go: it is ending.
    pub(crate) fn release_held_private(&mut self) {
        self.release_held_if(|h| h.jar.is_none());
    }

    /// Lets the pages kept in `jar` go: its logins are about to be deleted.
    pub(crate) fn release_held_in(&mut self, jar: JarId) {
        self.release_held_if(|h| h.jar == Some(jar));
    }

    /// Lets one kept page go.
    pub(crate) fn release_held_page(&mut self, key: Option<TabKey>) {
        self.release_held_if(|h| Some(h.key) == key);
    }

    /// Lets the pages of a folder or Space deleted from the shelf go.
    pub(crate) fn release_held_of(&mut self, id: ArchiveId) {
        self.release_held_if(|h| h.shelf == Some(id));
    }

    /// An Undo was just offered: what closed since the last one is its own.
    pub(crate) fn claim_held(&mut self) {
        self.held.offer = self.held.next;
        self.held.next += 1;
    }

    /// Whether something can still bring page `h` back to its tab.
    fn can_come_back(&self, h: &Held, undo: bool) -> bool {
        (undo && h.offer == self.held.offer)
            || self.closed.iter().any(|c| c.page == Some(h.key))
            || h.shelf.is_some_and(|id| self.b.archived_space(id).is_some() || self.b.archived_folders.iter().any(|a| a.id == id))
    }

    /// Lets kept pages go once nothing can bring them back, their time is up or newer ones took
    /// their place. Called every frame; returns the seconds until the next one's time is up.
    pub(crate) fn reap_held(&mut self, clock: f64) -> Option<f64> {
        if self.held.pages.is_empty() {
            return None;
        }
        for h in &mut self.held.pages {
            h.since.get_or_insert(clock);
        }
        let undo = self.toast.offers_undo() && self.can_undo_move();
        let offer = self.held.offer;
        let age = |h: &Held| clock - h.since.unwrap_or(clock);
        let mut go: Vec<TabKey> = vec![];
        let mut kept = 0;
        for h in self.held.pages.iter().rev() {
            if undo && h.offer == offer {
                continue;
            }
            let counts = h.busy || age(h) > ANSWER_GRACE;
            if !self.can_come_back(h, undo) || age(h) >= HELD_FOR || (counts && kept == HELD_MAX) {
                go.push(h.key);
            } else {
                kept += usize::from(counts);
            }
        }
        if !go.is_empty() {
            self.release_held_if(|h| go.contains(&h.key));
        }
        // Never zero: an Undo still on offer keeps its pages past their time.
        self.held.pages.iter().map(|h| (HELD_FOR - age(h)).max(1.0)).reduce(f64::min)
    }

    /// Undo put the closed tabs back: gives each its page. `ids`: the tabs in the order their
    /// pages were closed, when they came back under new ids. Pages no tab takes go.
    pub(crate) fn bring_back_held(&mut self, ids: Option<&[TabId]>) {
        let offer = self.held.offer;
        // They are back in the sidebar: no closed tabs any more.
        self.closed.retain(|c| c.offer != offer);
        self.give_pages(|h| h.offer == offer, ids);
    }

    /// The folder or Space `id` came back from the shelf as `ids`, its tabs in order: gives each
    /// its page.
    pub(crate) fn bring_back_shelved(&mut self, id: ArchiveId, ids: &[TabId]) {
        self.give_pages(|h| h.shelf == Some(id), Some(ids));
    }

    fn give_pages(&mut self, which: impl Fn(&Held) -> bool, ids: Option<&[TabId]>) {
        let (back, stay) = std::mem::take(&mut self.held.pages).into_iter().partition(which);
        self.held.pages = stay;
        let back: Vec<Held> = back;
        for h in back {
            let id = match ids {
                Some(ids) => ids.get(h.slot).copied().filter(|id| self.b.tab(*id).is_some_and(|t| t.url == h.closed_url)),
                None => Some(h.tab),
            };
            match id.filter(|id| self.fits(&h, *id)) {
                Some(id) => self.give_page(h, id),
                None => self.let_held_go(h),
            }
        }
    }

    /// Whether tab `id` can show page `h`: it is open, in the page's own cookie jar.
    fn fits(&self, h: &Held, id: TabId) -> bool {
        self.b.tab(id).is_some_and(|t| t.open) && self.b.tab_jar(id) == h.jar
    }

    /// Makes the kept page `h` tab `id`'s page, as it was.
    fn give_page(&mut self, h: Held, id: TabId) {
        // A tab has one page: a newer one is set aside before this (`set_newer_page_aside`).
        crate::sleep::let_page_go(self, id); // sweep: allow, defensive: every caller set a newer page aside, so there is none
        self.engine.send(Command::PromoteTab { from: h.key, to: id.0 });
        self.pages.install_live(id, crate::pages::LivePage::restored(h.jar, h.nav, h.secure, h.zoom));
        if let Some(t) = self.b.tab_mut(id) {
            t.url = h.url;
            t.title = h.title;
            t.loading = h.loading;
        }
        match h.icon {
            Some(i) => {
                self.favicons.insert(id, i);
            }
            None => {
                self.favicons.remove(&id);
            }
        }
        match h.icon_origin {
            Some(o) => {
                self.favicon_origin.insert(id, o);
            }
            None => {
                self.favicon_origin.remove(&id);
            }
        }
        self.hover_preview.on_tab_navigated(id);
        self.sleep.woke(id);
        self.audio.restore_sound(id, h.sound);
        self.sync_tab_audio_mute(id);
        if crate::sleep::in_view(self).contains(&Some(id)) {
            self.shown = None;
        }
    }

    /// Before a kept link takes an earlier page back: the page it was opened with since goes the
    /// way of any closed page, kept when something was typed in it too.
    pub(crate) fn set_newer_page_aside(&mut self, id: TabId) {
        if !self.pages.is_live(id) {
            return;
        }
        let Some((tab, kind)) = self.b.tab(id).cloned().zip(self.kind_of(id)) else { return };
        let page = self.hold_or_close(&tab, 0);
        self.forget_tab_visits(id);
        self.note_closed(&tab, kind, true, page);
        self.held.seal();
    }

    /// The pages the Undo on offer gives back to links that were opened again since: those newer
    /// pages step aside first, while the tabs still say where they are.
    pub(crate) fn clear_way_for_undo(&mut self) {
        let offer = self.held.offer;
        for id in self.held.pages.iter().filter(|h| h.offer == offer).map(|h| h.tab).collect::<Vec<_>>() {
            self.set_newer_page_aside(id);
        }
    }

    /// The kept page `key` is the one the tab about to reopen takes over.
    pub(crate) fn reopen_with(&mut self, key: Option<TabKey>) {
        self.held.reopening = self.held.take(key);
    }

    /// Gives kept link `id`, still in the sidebar, its page `key` back.
    pub(crate) fn give_link_its_page(&mut self, id: TabId, key: Option<TabKey>) {
        let Some(h) = self.held.take(key) else { return };
        self.set_newer_page_aside(id);
        let _ = self.b.restore_kept_tab_open(id, h.url.clone(), h.title.clone());
        if self.fits(&h, id) {
            self.give_page(h, id);
        } else {
            self.let_held_go(h);
        }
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
            Event::Busy { .. } => h.busy = true,
            // It closed itself: the tab opens at its address again.
            Event::Closed(_) => {
                let h = self.held.pages.remove(i);
                self.let_held_go(h);
            }
            _ => {}
        }
        true
    }
}
