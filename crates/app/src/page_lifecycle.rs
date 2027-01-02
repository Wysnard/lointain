//! What happens when a tab's page sleeps, is kept for its text, comes back, moves to another cookie
//! jar or is closed for good, and what the previews' pages report. It is built on
//! [`crate::pages::Pages`]: each way out drops all that is known of the page and closes what was open
//! on it. What is the tab's and not the page's (icon, mute, hint shown, hover picture) stays until the
//! tab itself is forgotten.

use lointain_core::page_op::OpEvent;
use lointain_core::url;
use lointain_core::{JarId, SpaceId, Tab, TabId};
use lointain_engine::{Command, Event, PageKey};
use rune::Tx;

use crate::link_preview::PreviewPage;
use crate::pages::LivePage;
use crate::state::State;

/// A kept page on its way back to a tab (`held.rs`).
pub(crate) struct RestoredPage {
    pub from: PageKey,
    pub page: LivePage,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub icon: Option<rune::Pixels>,
    pub icon_origin: Option<String>,
    pub sound: crate::audio::TabSound,
}

impl State {
    // ---- what is open on a page -------------------------------------------------------------

    /// Closes what is open on `id`'s page (hovered link, find, site panel, zoom, back list), and nothing
    /// of another tab's. A Link Preview opened from it stays: see [`Self::close_link_preview_of_tab`].
    pub(crate) fn detach_page_ui(&mut self, id: TabId) {
        self.link_status.clear_tab(id);
        crate::find::on_page_gone(self, id);
        if self.site_info.as_ref().is_some_and(|i| i.tab == id) {
            self.close_site_info();
        }
        if self.zoom_popover.as_ref().is_some_and(|p| p.tab == id) {
            self.close_zoom_popover();
        }
        let nav_on_tab = self.nav_history.open.as_ref().is_some_and(|m| m.tab == id)
            || self.nav_history.pending_open.as_ref().is_some_and(|p| p.tab == id);
        if nav_on_tab {
            self.close_nav_history();
        }
    }

    /// Gives the keys to `tab`'s page if it is open in the active Space, else to the active tab's,
    /// else (a native page, an empty Space) to Lointain's own UI.
    pub(crate) fn focus_page_or_ui(&mut self, tab: Option<TabId>) {
        let target = tab
            .filter(|id| self.b.tab(*id).is_some_and(|t| t.open && t.space == self.b.active_space))
            .or(self.b.current().active);
        match target {
            Some(id) if !self.is_native_tab(id) => self.engine.send(Command::FocusPage(id.into())),
            _ => self.engine.send(Command::FocusUi),
        }
    }

    /// Closes the Link Preview opened from `id`. Not done for a page that sleeps or changes jar
    /// ([`Self::rehome_pages`]): the preview stays, and becomes a tab in its own jar or opens afresh.
    pub(crate) fn close_link_preview_of_tab(&mut self, id: TabId) {
        if self.link_preview.as_ref().is_some_and(|p| p.source_tab == Some(id)) {
            self.close_link_preview_quiet();
        }
    }

    /// For after the sidebar or the split changed (a move, a drop, an Undo). A `LinkPreview`
    /// belongs to the page it was opened from: while that page is in view it stays and takes the
    /// keys, and once it is out of view, whatever took it, the preview closes. True when one stays.
    pub(crate) fn keys_to_link_preview(&mut self) -> bool {
        self.close_link_preview_left_behind();
        let Some(key) = self.link_preview.as_ref().map(|p| p.key) else { return false };
        self.engine.send(Command::FocusPage(key));
        true
    }

    /// Closes a `LinkPreview` whose page is out of view (with no page, whose Space is).
    fn close_link_preview_left_behind(&mut self) {
        let Some(p) = &self.link_preview else { return };
        let in_view = match p.source_tab {
            Some(t) => crate::sleep::in_view(self).contains(&Some(t)),
            None => p.source_space == self.b.active_space,
        };
        if !in_view {
            self.close_link_preview_quiet();
        }
    }

    // ---- sleep ------------------------------------------------------------------------------

    /// Lets `id`'s page go and keeps its row. False when it has no live page.
    pub(crate) fn sleep_live_page(&mut self, id: TabId, clock: f64) -> bool {
        if self.pages.take_live(id).is_none() {
            return false;
        }
        self.engine.send(Command::CloseTab(id.into()));
        self.sleep.on_tab_slept(id, clock);
        self.detach_page_ui(id);
        self.forget_tab_visits(id);
        self.audio.on_tab_slept(id);
        // An agent's operation waiting on this page is answered (`ipc.rs`).
        crate::ipc::on_page_event(self, OpEvent::Slept { tab: id.0 });
        if let Some(t) = self.b.tab_mut(id) {
            t.loading = false;
        }
        if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
            eprintln!("[sleep] tab={} asleep", id.0);
        }
        true
    }

    // ---- keep for its text ------------------------------------------------------------------

    /// Takes `before`'s live page off it, to be kept for its text. `None`: there is nothing to keep (no
    /// live page, a broken one, or the last of the private session), and it is closed.
    /// `StopFinding` goes before the caller's `HoldTab`, so a kept page has no old highlights.
    pub(crate) fn detach_for_hold(&mut self, before: &Tab) -> Option<LivePage> {
        let id = before.id;
        let had_find = self.find.tab == Some(id);
        self.close_link_preview_of_tab(id);
        self.detach_page_ui(id);
        self.forget_tab_visits(id);
        let Some(page) = self.pages.take_live(id) else {
            self.engine.send(Command::CloseTab(id.into()));
            return None;
        };
        // The last private page takes the session with it: nothing of it may wait.
        let session_over = self.b.space(before.space).is_some_and(|s| s.private && s.is_empty());
        let broken = page.meta.recovery.is_some();
        if session_over || broken {
            self.engine.send(Command::CloseTab(id.into()));
            return None;
        }
        if had_find {
            self.engine.send(Command::StopFinding(id.into()));
        }
        Some(page)
    }

    /// Keeps `before`'s page for its text (`hold`), or closes it at once if it `had_page`.
    pub(crate) fn close_or_hold_page(&mut self, before: &Tab, hold: bool, had_page: bool) -> Option<lointain_core::HeldPage> {
        if hold {
            return self.hold_or_close(before, 0);
        }
        if had_page {
            let id = before.id;
            self.close_link_preview_of_tab(id);
            self.detach_page_ui(id);
            self.forget_tab_visits(id);
            self.pages.take_live(id);
            self.engine.send(Command::CloseTab(id.into()));
        }
        None
    }

    // ---- come back, or from a preview -------------------------------------------------------

    /// Puts a kept page back on `id`, in place of whatever was there.
    pub(crate) fn install_restored_page(&mut self, id: TabId, r: RestoredPage) {
        let now = self.sleep.now();
        // A preview opened from the page replaced here goes with it, and so does one whose page
        // is out of view. A page coming back beside the preview's own leaves it open.
        self.close_link_preview_of_tab(id);
        self.close_link_preview_left_behind();
        // Every caller sets a newer page aside first, so there is normally none to close.
        if !self.sleep_live_page(id, now) {
            self.detach_page_ui(id);
        }
        self.engine.send(Command::PromoteTab { from: r.from, to: id.into() });
        self.pages.install_live(id, r.page);
        if let Some(t) = self.b.tab_mut(id) {
            t.url = r.url;
            t.title = r.title;
            t.loading = r.loading;
        }
        match r.icon {
            Some(i) => {
                self.favicons.insert(id, i);
            }
            None => {
                self.favicons.remove(&id);
            }
        }
        match r.icon_origin {
            Some(o) => {
                self.favicon_origin.insert(id, o);
            }
            None => {
                self.favicon_origin.remove(&id);
            }
        }
        self.hover_preview.on_tab_navigated(id);
        self.sleep.woke(id);
        self.audio.restore_sound(id, r.sound);
        self.sync_tab_audio_mute(id);
        if crate::sleep::in_view(self).contains(&Some(id)) {
            self.shown = None;
        }
    }

    /// Turns a preview's page into tab `id`'s own if both are in the same jar; otherwise closes it and
    /// opens `url` afresh in the tab's.
    fn promote_preview_page(&mut self, from: PageKey, id: TabId, private: bool, page: &PreviewPage, url: &str) {
        let made_in = (!private).then_some(JarId(page.jar));
        if self.b.tab_jar(id) == made_in {
            self.note_page_jar(id, made_in);
            self.pages.set_secure(id, page.secure);
            self.engine.send(Command::PromoteTab { from, to: id.into() });
        } else {
            self.engine.send(Command::CloseTab(from));
            self.create_page(id, url::with_pdf_navpanes_hidden(url));
        }
        self.sleep.woke(id);
        self.sync_tab_audio_mute(id);
    }

    /// Opens a preview's page as a tab of `space`, selected and with the keys. With no such Space the
    /// page closes.
    pub(crate) fn preview_to_tab(&mut self, from: PageKey, space: Option<SpaceId>, private: bool, page: &PreviewPage) -> Option<TabId> {
        let clean = url::strip_pdf_navpanes(&page.url);
        let Some((space, id)) = space.and_then(|sp| Some((sp, self.b.new_tab(sp, &clean).ok()?))) else {
            self.engine.send(Command::CloseTab(from));
            return None;
        };
        if let Some(t) = self.b.tab_mut(id) {
            if !page.title.is_empty() {
                t.title = page.title.clone();
            }
            t.loading = page.loading;
        }
        self.promote_preview_page(from, id, private, page, &clean);
        if space != self.b.active_space {
            let _ = self.b.switch_space(space);
        }
        let _ = self.b.select_tab(id);
        if private {
            self.private_pages += 1;
        } else {
            self.record_visit(id, &clean, &page.title);
            self.dirty = true;
        }
        self.engine.send(Command::FocusPage(id.into()));
        Some(id)
    }

    // ---- another jar ------------------------------------------------------------------------

    /// After tabs move between Spaces: closes each page whose jar is no longer its Space's. The ones in
    /// view open again in the new jar with the keys, the others stay asleep. Returns how many moved.
    pub fn rehome_pages(&mut self) -> usize {
        let moved: Vec<TabId> = self
            .pages
            .live_jars()
            .filter(|&(id, jar)| self.b.tab(id).is_some() && self.b.tab_jar(id) != jar)
            .map(|(id, _)| id)
            .collect();
        let now = self.sleep.now();
        for &id in &moved {
            self.sleep_live_page(id, now);
        }
        let view = crate::sleep::in_view(self);
        for id in view.into_iter().flatten().filter(|id| moved.contains(id)) {
            self.ensure_engine_tab(id);
            self.engine.send(Command::FocusPage(id.into()));
        }
        moved.len()
    }

    /// The same for one tab about to be shown.
    pub(crate) fn rehome_tab_if_mismatched(&mut self, id: TabId) {
        if self.pages.jar(id).is_some_and(|jar| jar != self.b.tab_jar(id)) {
            let now = self.sleep.now();
            self.sleep_live_page(id, now);
        }
    }

    // ---- closed for good --------------------------------------------------------------------

    /// Drops all that is kept for `id`, its page's and its own, but the icon if `keep_icon`.
    pub(crate) fn forget_tab(&mut self, id: TabId, keep_icon: bool) {
        self.close_link_preview_of_tab(id);
        self.pages.remove(id);
        self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
        if !keep_icon {
            self.favicons.remove(&id);
            self.favicon_origin.remove(&id);
        }
        self.hinted.retain(|(t, _)| *t != id);
        self.detach_page_ui(id);
        self.forget_tab_visits(id);
        if self.hovered == Some(id) {
            self.hovered = None;
        }
        if self.focused_tab == Some(id) {
            self.focused_tab = None;
        }
        if self.tab_menu.as_ref().is_some_and(|m| m.targets_tab(id)) {
            self.dismiss_tab_menu_quiet();
        }
        self.nav_history.forget_tab(id);
        self.sync_nav_history_host();
        self.hover_preview.on_tab_closed(id);
        self.sleep.forget(id);
        self.audio.forget_tab(id);
        // An agent's operation waiting on this page is answered (`ipc.rs`).
        crate::ipc::on_page_event(self, OpEvent::Closed { tab: id.0 });
    }

    /// Closes `id`'s page without keeping it, and forgets the tab.
    pub(crate) fn close_and_forget_tab(&mut self, id: TabId, keep_icon: bool) {
        if self.pages.take_live(id).is_some() {
            self.engine.send(Command::CloseTab(id.into()));
        }
        self.forget_tab(id, keep_icon);
    }

    /// Keeps the pages of a Space put on the shelf, in order, so typed text comes back with it.
    pub(crate) fn shelve_space_tabs(&mut self, tabs: &[Tab]) {
        for (slot, tab) in tabs.iter().enumerate() {
            if self.pages.is_live(tab.id) {
                self.hold_or_close(tab, slot);
            }
            self.forget_tab(tab.id, false);
        }
    }

    /// Notes a page's crash for a report (not during private browsing).
    pub(crate) fn record_page_crash(&mut self, status: &str, code: i32) {
        let private = self.b.private_space().is_some();
        self.reports.record_failure(
            private,
            lointain_core::report::Failure::PageCrashed {
                status: lointain_core::report::known_page_status(status),
                code: (code != 0).then_some(code),
            },
        );
    }

    // ---- the end of private browsing --------------------------------------------------------

    /// Closes every private page, the preview's and the kept ones too, before `EndPrivate`: Chromium
    /// drops the session's jar on it.
    pub(crate) fn teardown_private_pages(&mut self, closed: &[TabId]) {
        if self.link_preview.as_ref().is_some_and(|p| p.private) {
            self.close_link_preview_quiet();
        }
        self.nav_history.clear_private_icons();
        self.hover_preview.on_private_ended(closed);
        self.audio.on_private_ended(closed);
        for &t in closed {
            self.close_and_forget_tab(t, false);
        }
        // Nothing of the session waits to come back either.
        self.release_held_private();
        self.engine.send(Command::EndPrivate);
    }

    // ---- the previews' pages ----------------------------------------------------------------

    fn preview_page_mut(&mut self, key: PageKey) -> Option<&mut PreviewPage> {
        let link = self.link_preview.as_mut().filter(|p| p.key == key).map(|p| &mut p.page);
        link.or_else(|| self.quick_preview.as_mut().filter(|q| q.key == key).map(|q| &mut q.page))
    }

    /// Closes the preview that has `key`, each its own way.
    pub(crate) fn dismiss_preview_by_key(&mut self, key: PageKey, tx: &mut Tx) -> bool {
        if self.link_preview.as_ref().is_some_and(|p| p.key == key) {
            return self.dismiss_link_preview(tx);
        }
        if self.quick_preview.as_ref().is_some_and(|q| q.key == key) {
            return self.dismiss_quick_preview(tx);
        }
        false
    }

    /// What a preview's page reports. `Some(redraw)` for every event about one, open or gone; `None` for
    /// a tab's, and for what goes the same way for both (`OpenTab`, `Download`, a menu).
    pub(crate) fn on_preview_event(&mut self, e: &Event) -> Option<bool> {
        use Event as E;
        let key = match e {
            E::Url(k, _)
            | E::Title(k, _)
            | E::Loaded(k)
            | E::LoadFailed(k, _)
            | E::Crashed(k)
            | E::Closed(k)
            | E::PageFocused(k) => *k,
            E::Loading { tab, .. } | E::CrashedDetail { tab, .. } => *tab,
            _ => return None,
        };
        if !key.is_preview() {
            return None;
        }
        match e {
            E::Url(_, raw) => {
                let u = url::strip_pdf_navpanes(raw);
                let Some(p) = self.preview_page_mut(key) else { return Some(false) };
                if p.url != u && !u.is_empty() && !u.starts_with("chrome-error:") && !url::is_internal(&u) {
                    p.url = u;
                    p.failed = false;
                    return Some(true);
                }
                Some(false)
            }
            E::Title(_, title) => {
                let Some(p) = self.preview_page_mut(key) else { return Some(false) };
                if p.title != *title {
                    p.title = title.clone();
                    return Some(true);
                }
                Some(false)
            }
            E::Loading { loading, secure, .. } => {
                let Some(p) = self.preview_page_mut(key) else { return Some(false) };
                let changed = p.loading != *loading || p.secure != *secure;
                p.loading = *loading;
                p.secure = *secure;
                Some(changed)
            }
            E::Loaded(_) => {
                if let Some(p) = self.preview_page_mut(key) {
                    p.failed = false;
                }
                Some(false)
            }
            E::LoadFailed(_, _) | E::Crashed(_) => {
                let Some(p) = self.preview_page_mut(key) else { return Some(false) };
                p.loading = false;
                p.failed = true;
                Some(true)
            }
            E::CrashedDetail { status, code, .. } => {
                if self.preview_page_mut(key).is_some() {
                    self.record_page_crash(status, *code);
                }
                Some(false)
            }
            E::Closed(_) => {
                if let Some(preview) = self.link_preview.take_if(|p| p.key == key) {
                    self.hide_preview_overlay();
                    self.focus_page_or_ui(preview.source_tab);
                    return Some(true);
                }
                if self.quick_preview.as_ref().is_some_and(|q| q.key == key) {
                    self.quick_preview = None;
                    self.hide_quick_window();
                    return Some(true);
                }
                Some(false)
            }
            // The keys going to a preview change nothing in the main window.
            E::PageFocused(_) => Some(false),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use lointain_core::HeldPage;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;

    use lointain_core::Browser;
    use lointain_core::config::Config;
    use lointain_core::theme::Theme;
    use lointain_engine::seam::Replay;

    use super::*;

    fn test_state() -> (State, Rc<RefCell<Replay>>) {
        let (engine, replay) = Replay::shared(vec![]);
        let mut b = Browser::new("Personal");
        b.new_space("Work");
        b.switch_space(b.spaces[0].id).unwrap();
        let mut s = State::with(
            PathBuf::from("/nonexistent"),
            Config::default(),
            Theme::default_theme(),
            b,
            vec![],
            engine,
        );
        s.engine_live = true;
        (s, replay)
    }

    fn seed_popovers(s: &mut State, tab: TabId) {
        s.site_info = Some(crate::site_info::SiteInfo::demo(tab, "https://example.test/page"));
        s.zoom_popover = Some(crate::zoom::ZoomPopover {
            tab,
            auto_dismiss: false,
            dismiss_at: None,
            hovered: false,
            keyboard_active: false,
            revealed_peek: false,
        });
        s.nav_history.seed_open(
            tab,
            crate::nav_history::NavDirection::Back,
            [0.0, 0.0, 20.0, 20.0],
            false,
            vec![],
            0,
        );
        s.find.tab = Some(tab);
        s.find.found = Some(crate::find::Found { count: 3, active: 1 });
        s.link_status.set_demo(tab, "https://hover.test/", false);
    }

    fn open_preview_from(s: &mut State, tab: TabId) -> PageKey {
        s.open_link_preview(Some(tab), "https://preview.test/", false, &mut Tx::default());
        s.link_preview.as_ref().unwrap().key
    }

    #[test]
    fn detach_page_ui_clears_matching_tab_popovers_and_spares_other_tabs() {
        let (mut s, _replay) = test_state();
        let sp = s.b.active_space;
        let a = s.b.new_tab(sp, "https://a.test/").unwrap();
        let b = s.b.new_tab(sp, "https://b.test/").unwrap();

        seed_popovers(&mut s, a);
        // Detaching `b` leaves all of `a`'s popovers intact.
        s.detach_page_ui(b);
        assert!(s.site_info.as_ref().is_some_and(|i| i.tab == a));
        assert!(s.zoom_popover.as_ref().is_some_and(|p| p.tab == a));
        assert!(s.nav_history.open.as_ref().is_some_and(|m| m.tab == a));
        assert_eq!(s.find.tab, Some(a));
        assert!(s.link_status.active.is_some());

        // Detaching `a` clears every page-bound popover on `a`.
        s.detach_page_ui(a);
        assert!(s.site_info.is_none());
        assert!(s.zoom_popover.is_none());
        assert!(s.nav_history.open.is_none());
        assert_eq!(s.find.tab, None);
        assert_eq!(s.find.found, None);
        assert!(s.link_status.active.is_none());
    }

    #[test]
    fn sleep_live_page_noop_when_detached_and_detaches_popovers_when_live() {
        let (mut s, replay) = test_state();
        let sp = s.b.active_space;
        let t = s.b.new_tab(sp, "https://sleep.test/").unwrap();

        // Precondition: no live page -> no-op, zero commands.
        seed_popovers(&mut s, t);
        assert!(!s.sleep_live_page(t, 100.0));
        assert!(replay.borrow().sent.is_empty());
        assert!(s.site_info.is_some(), "no-op sleep must not touch popovers");

        // Live page: drops Live, sends CloseTab, detaches all popovers, preserves tab-lifetime state.
        s.pages.attach_live(t, s.b.tab_jar(t));
        let px = rune::Pixels::from_rgba(1, 1, vec![1, 2, 3, 255]);
        s.favicons.insert(t, px);
        s.favicon_origin.insert(t, "https://sleep.test".into());
        s.hinted.insert((t, "sleep.test".into()));
        s.audio.seed_playing(t);
        s.audio.seed_muted(t);
        assert!(s.sleep_live_page(t, 200.0));
        assert!(!s.pages.has_any_state(t));
        assert!(replay.borrow().sent.contains(&Command::CloseTab(t.into())));
        assert!(s.site_info.is_none() && s.zoom_popover.is_none() && s.nav_history.open.is_none());
        assert!(s.find.tab.is_none() && s.link_status.active.is_none());
        assert!(!s.audio.is_playing(t) && s.audio.is_tab_muted(t));
        assert!(s.favicons.contains_key(&t) && s.favicon_origin.contains_key(&t));
        assert!(s.hinted.contains(&(t, "sleep.test".into())));
    }

    #[test]
    fn on_preview_event_unifies_metadata_and_preserves_link_vs_quick_differences() {
        let (mut s, replay) = test_state();
        let sp = s.b.active_space;
        let tab = s.b.new_tab(sp, "https://origin.test/").unwrap();
        s.pages.attach_live(tab, s.b.tab_jar(tab));
        let mut tx = Tx::default();

        // Open both LinkPreview and QuickPreview simultaneously.
        s.open_link_preview(Some(tab), "https://lp.test/start", false, &mut tx);
        s.open_quick_preview("https://qp.test/start", &mut tx);
        let lp_key = s.link_preview.as_ref().unwrap().key;
        let qp_key = s.quick_preview.as_ref().unwrap().key;
        assert_ne!(lp_key, qp_key);

        // Shared metadata events work identically on both.
        for (key, prefix) in [(lp_key, "lp"), (qp_key, "qp")] {
            assert_eq!(s.on_preview_event(&Event::Url(key, format!("https://{prefix}.test/doc.pdf#navpanes=0"))), Some(true));
            assert_eq!(s.on_preview_event(&Event::Url(key, format!("https://{prefix}.test/doc.pdf"))), Some(false));
            assert_eq!(s.on_preview_event(&Event::Url(key, "lointain://settings".into())), Some(false));
            assert_eq!(s.on_preview_event(&Event::Title(key, format!("{prefix} title"))), Some(true));
            assert_eq!(s.on_preview_event(&Event::Title(key, format!("{prefix} title"))), Some(false));
            assert_eq!(s.on_preview_event(&Event::Loading { tab: key, loading: false, back: true, forward: false, secure: true }), Some(true));
            assert_eq!(s.on_preview_event(&Event::Loading { tab: key, loading: false, back: true, forward: false, secure: true }), Some(false));
            assert_eq!(s.on_preview_event(&Event::LoadFailed(key, "https://err.test/".into())), Some(true));
            assert_eq!(s.on_preview_event(&Event::Loaded(key)), Some(false));
            assert_eq!(s.on_preview_event(&Event::Crashed(key)), Some(true));
            assert_eq!(s.on_preview_event(&Event::PageFocused(key)), Some(false));
        }
        let lp = s.link_preview.as_ref().unwrap();
        assert_eq!((lp.page.url.as_str(), lp.page.title.as_str(), lp.page.loading, lp.page.secure, lp.page.failed), ("https://lp.test/doc.pdf", "lp title", false, true, true));
        let qp = s.quick_preview.as_ref().unwrap();
        assert_eq!((qp.page.url.as_str(), qp.page.title.as_str(), qp.page.loading, qp.page.secure, qp.page.failed), ("https://qp.test/doc.pdf", "qp title", false, true, true));

        // Regular tab events return None (never intercepted).
        assert_eq!(s.on_preview_event(&Event::Url(tab.into(), "https://origin.test/2".into())), None);
        // Passthrough events (`OpenTab`) from a preview key return None so they still route normally.
        assert_eq!(
            s.on_preview_event(&Event::OpenTab { from: lp_key, url: "https://child.test/".into(), foreground: true, private: false }),
            None
        );

        // Intentional difference on Closed: QuickPreview hides standalone without focusing main page;
        // LinkPreview restores focus to the active non-native tab in the main window.
        let before_qp = replay.borrow().sent.len();
        assert_eq!(s.on_preview_event(&Event::Closed(qp_key)), Some(true));
        assert!(s.quick_preview.is_none());
        assert!(replay.borrow().sent[before_qp..].is_empty(), "QuickPreview self-close must not focus main page");

        let before_lp = replay.borrow().sent.len();
        assert_eq!(s.on_preview_event(&Event::Closed(lp_key)), Some(true));
        assert!(s.link_preview.is_none());
        assert_eq!(replay.borrow().sent[before_lp..], vec![Command::FocusPage(tab.into())]);

        // Self-closing LinkPreview when active tab is native (Settings) or Space is empty restores
        // focus via `focus_page_or_ui`, matching `dismiss_link_preview` (including
        // targeting `source_tab` when open in the same Space in a split).
        let split_partner = s.b.new_tab(sp, "https://partner.test/").unwrap();
        s.pages.attach_live(split_partner, s.b.tab_jar(split_partner));
        s.b.select_tab(tab).unwrap();
        s.open_link_preview(Some(split_partner), "https://lp-split.test/", false, &mut tx);
        let lp_split_key = s.link_preview.as_ref().unwrap().key;
        let before_split = replay.borrow().sent.len();
        assert_eq!(s.on_preview_event(&Event::Closed(lp_split_key)), Some(true));
        assert_eq!(replay.borrow().sent[before_split..], vec![Command::FocusPage(split_partner.into())]);

        let settings = s.b.new_tab(sp, lointain_core::url::SETTINGS_URL).unwrap();
        s.b.select_tab(settings).unwrap();
        s.open_link_preview(Some(settings), "https://lp-native.test/", false, &mut tx);
        let lp_native_key = s.link_preview.as_ref().unwrap().key;
        let before_native = replay.borrow().sent.len();
        assert_eq!(s.on_preview_event(&Event::Closed(lp_native_key)), Some(true));
        assert_eq!(replay.borrow().sent[before_native..], vec![Command::FocusUi]);

        let work = s.b.spaces[1].id;
        s.b.switch_space(work).unwrap();
        assert!(s.b.current().active.is_none());
        s.open_link_preview(None, "https://lp-empty.test/", false, &mut tx);
        let lp_empty_key = s.link_preview.as_ref().unwrap().key;
        let before_empty = replay.borrow().sent.len();
        assert_eq!(s.on_preview_event(&Event::Closed(lp_empty_key)), Some(true));
        assert_eq!(replay.borrow().sent[before_empty..], vec![Command::FocusUi]);

        // Stale preview keys return Some(false) with zero commands and zero failure reports.
        let before_stale = replay.borrow().sent.len();
        assert_eq!(s.on_preview_event(&Event::Url(lp_key, "https://stale.test/".into())), Some(false));
        assert_eq!(s.on_preview_event(&Event::Crashed(qp_key)), Some(false));
        assert_eq!(s.on_preview_event(&Event::Closed(lp_key)), Some(false));
        assert!(replay.borrow().sent[before_stale..].is_empty());
        let crash = Event::CrashedDetail { tab: lp_key, status: "crashed".into(), code: 11, error: String::new() };
        assert_eq!(s.on_preview_event(&crash), Some(false));
        crate::report::open_feedback(&mut s, &mut tx);
        assert!(!s.reports.card.as_ref().unwrap().report().text.contains("RECENT FAILURES"));
    }

    #[test]
    fn detach_for_hold_stops_finding_before_hold_and_closes_broken_or_last_private() {
        let (mut s, replay) = test_state();
        let sp = s.b.active_space;
        let healthy = s.b.new_tab(sp, "https://healthy.test/").unwrap();
        let broken = s.b.new_tab(sp, "https://broken.test/").unwrap();
        let detached = s.b.new_tab(sp, "https://detached.test/").unwrap();
        s.pages.attach_live(healthy, s.b.tab_jar(healthy));
        s.pages.set_nav(healthy, crate::state::Nav { back: true, forward: false });
        s.pages.set_zoom(healthy, crate::zoom::ZoomLevel { percent: 125, can_in: true, can_out: true });
        s.pages.attach_live(broken, s.b.tab_jar(broken));
        s.pages.set_recovery(broken, crate::recovery::RecoveryState::unavailable("https://broken.test/"));

        // 1. Healthy live page with active Find + popovers -> detaches popovers, sends StopFinding
        //    (not CloseTab), returns Some(LivePage).
        seed_popovers(&mut s, healthy);
        s.visit_owed(healthy);
        let tab_h = s.b.tab(healthy).cloned().unwrap();
        let from = replay.borrow().sent.len();
        let taken = s.detach_for_hold(&tab_h).expect("healthy live page is holdable");
        assert_eq!(taken.jar, s.b.tab_jar(healthy));
        assert_eq!(taken.meta.nav, Some(crate::state::Nav { back: true, forward: false }));
        assert_eq!(taken.meta.zoom.map(|z| z.percent), Some(125));
        assert!(!s.pages.has_any_state(healthy));
        assert!(s.site_info.is_none() && s.zoom_popover.is_none() && s.nav_history.open.is_none());
        assert!(s.find.tab.is_none() && s.link_status.active.is_none());
        assert_eq!(replay.borrow().sent[from..], vec![Command::StopFinding(healthy.into())]);

        // 2. Broken/recovery live page -> detaches popovers, sends CloseTab immediately, returns None.
        seed_popovers(&mut s, broken);
        let tab_b = s.b.tab(broken).cloned().unwrap();
        let from = replay.borrow().sent.len();
        assert!(s.detach_for_hold(&tab_b).is_none());
        assert!(!s.pages.has_any_state(broken));
        assert!(s.site_info.is_none() && s.zoom_popover.is_none() && s.nav_history.open.is_none());
        assert_eq!(replay.borrow().sent[from..], vec![Command::CloseTab(broken.into())]);

        // 3. Detached/non-live tab -> detaches popovers, sends CloseTab, returns None.
        seed_popovers(&mut s, detached);
        let tab_d = s.b.tab(detached).cloned().unwrap();
        let from = replay.borrow().sent.len();
        assert!(s.detach_for_hold(&tab_d).is_none());
        assert!(s.site_info.is_none() && s.find.tab.is_none());
        assert_eq!(replay.borrow().sent[from..], vec![Command::CloseTab(detached.into())]);

        // 4. Last private page closing (space is now private & empty) -> CloseTab, never held.
        s.open_private();
        let p_sp = s.b.active_space;
        let p_tab = s.b.new_tab(p_sp, "https://secret.test/").unwrap();
        s.pages.attach_live(p_tab, None);
        let tab_p = s.b.tab(p_tab).cloned().unwrap();
        let _ = s.b.close_page(p_tab);
        let from = replay.borrow().sent.len();
        assert!(s.detach_for_hold(&tab_p).is_none());
        assert_eq!(replay.borrow().sent[from..], vec![Command::CloseTab(p_tab.into())]);

        // 5. `close_or_hold_page(hold=false, had_page=true)` closes link_preview + detaches UI +
        //    drops live page + sends CloseTab; `had_page=false` is a no-op.
        let mut tx = Tx::default();
        s.b.switch_space(sp).unwrap();
        let immediate = s.b.new_tab(sp, "https://immediate.test/").unwrap();
        s.pages.attach_live(immediate, s.b.tab_jar(immediate));
        s.open_link_preview(Some(immediate), "https://imm-preview.test/", false, &mut tx);
        let imm_preview_key = s.link_preview.as_ref().unwrap().key;
        seed_popovers(&mut s, immediate);
        let tab_i = s.b.tab(immediate).cloned().unwrap();
        let from = replay.borrow().sent.len();
        assert!(s.close_or_hold_page(&tab_i, false, false).is_none());
        assert!(replay.borrow().sent[from..].is_empty(), "had_page=false sends no CloseTab");
        assert!(s.close_or_hold_page(&tab_i, false, true).is_none());
        assert!(s.link_preview.is_none() && s.site_info.is_none() && !s.pages.is_live(immediate));
        assert_eq!(replay.borrow().sent[from..], vec![Command::CloseTab(imm_preview_key), Command::CloseTab(immediate.into())]);
    }

    #[test]
    fn install_restored_page_detaches_stale_popovers_resets_meta_and_cancels_pending_sleep() {
        let (mut s, replay) = test_state();
        let sp = s.b.active_space;
        let t = s.b.new_tab(sp, "https://newer.test/").unwrap();
        s.pages.attach_live(t, s.b.tab_jar(t));
        s.pages.set_recovery(t, crate::recovery::RecoveryState::unavailable("https://newer.test/"));
        let px = rune::Pixels::from_rgba(1, 1, vec![9, 8, 7, 255]);
        s.favicons.insert(t, px.clone());
        s.favicon_origin.insert(t, "https://newer.test".into());
        s.audio.seed_playing(t);
        s.audio.seed_muted(t);
        s.shown = Some((Some(t), [0.0, 0.0, 800.0, 600.0], None));

        let from_key = lointain_engine::PageKey::Held(HeldPage(7));
        let preview = open_preview_from(&mut s, t);
        seed_popovers(&mut s, t);
        let from = replay.borrow().sent.len();
        s.install_restored_page(
            t,
            RestoredPage {
                from: from_key,
                page: LivePage::restored(s.b.tab_jar(t), Some(crate::state::Nav { back: true, forward: true }), Some(true), None),
                url: "https://restored.test/draft".into(),
                title: "Restored Draft".into(),
                loading: false,
                icon: None,
                icon_origin: None,
                sound: crate::audio::TabSound::default(),
            },
        );
        let sent = replay.borrow().sent[from..].to_vec();
        assert!(sent.contains(&Command::CloseTab(t.into())), "defensive drop of lingering live page: {sent:?}");
        assert!(sent.contains(&Command::PromoteTab { from: from_key, to: t.into() }), "promoted held key: {sent:?}");
        assert!(s.pages.is_live(t) && !s.pages.is_failed(t));
        assert_eq!(s.pages.nav(t), Some(crate::state::Nav { back: true, forward: true }));
        assert_eq!(s.pages.secure(t), Some(true));
        assert_eq!(s.b.tab(t).map(|tab| (tab.url.as_str(), tab.title.as_str(), tab.loading)), Some(("https://restored.test/draft", "Restored Draft", false)));
        assert!(!s.favicons.contains_key(&t) && !s.favicon_origin.contains_key(&t));
        assert!(!s.audio.is_playing(t) && !s.audio.is_tab_muted(t));
        assert!(s.site_info.is_none() && s.zoom_popover.is_none() && s.nav_history.open.is_none());
        assert!(s.find.tab.is_none() && s.link_status.active.is_none());
        assert!(s.shown.is_none(), "in-view restored tab invalidates shown");
        assert!(sent.contains(&Command::CloseTab(preview)) && s.link_preview.is_none(), "the preview opened from it goes too");

        // With the newer page already set aside, what was open on it still closes.
        s.pages.take_live(t);
        seed_popovers(&mut s, t);
        s.install_restored_page(
            t,
            RestoredPage {
                from: PageKey::Held(HeldPage(8)),
                page: LivePage::restored(s.b.tab_jar(t), None, None, None),
                url: "https://restored.test/second".into(),
                title: String::new(),
                loading: false,
                icon: None,
                icon_origin: None,
                sound: Default::default(),
            },
        );
        assert!(s.site_info.is_none() && s.zoom_popover.is_none() && s.nav_history.open.is_none());
        assert!(s.find.tab.is_none() && s.link_status.active.is_none());
    }

    #[test]
    fn a_preview_with_no_space_to_become_a_tab_in_is_closed() {
        let (mut s, replay) = test_state();
        let (key, tabs) = (PageKey::Preview(3), s.b.tabs.len());
        assert!(s.preview_to_tab(key, None, false, &PreviewPage::opening(0, "https://gone.test/".into())).is_none());
        assert_eq!(replay.borrow().sent, [Command::CloseTab(key)]);
        assert_eq!(s.b.tabs.len(), tabs);
    }

    #[test]
    fn a_tab_closed_for_good_leaves_nothing() {
        let (mut s, replay) = test_state();
        let vis = s.b.new_tab(s.b.active_space, "https://vis.test/").unwrap();
        s.pages.attach_live(vis, s.b.tab_jar(vis));
        let px = rune::Pixels::from_rgba(1, 1, vec![4, 5, 6, 255]);
        s.favicons.insert(vis, px);
        s.favicon_origin.insert(vis, "https://vis.test".into());
        s.hinted.insert((vis, "vis.test".into()));
        s.hovered = Some(vis);
        s.focused_tab = Some(vis);
        s.push_toast(lointain_core::toast::Toast::info("tab note").with_source(lointain_core::toast::ToastSource::Tab(vis.0)));
        seed_popovers(&mut s, vis);
        let from = replay.borrow().sent.len();
        s.close_and_forget_tab(vis, false);
        assert!(replay.borrow().sent[from..].contains(&Command::CloseTab(vis.into())));
        assert!(!s.pages.has_any_state(vis) && !s.favicons.contains_key(&vis) && !s.favicon_origin.contains_key(&vis));
        assert!(s.hinted.is_empty() && s.hovered.is_none() && s.focused_tab.is_none());
        assert!(s.visible_toast().is_none(), "forget_tab clears tab-scoped toast");
        assert!(s.site_info.is_none() && s.zoom_popover.is_none() && s.nav_history.open.is_none());
    }

    #[test]
    fn shelving_a_space_holds_its_live_pages_and_closes_their_link_preview() {
        let (mut s, replay) = test_state();
        let sp = s.b.active_space;
        let mut tx = Tx::default();
        let t1 = s.b.new_tab(sp, "https://shelve-1.test/").unwrap();
        let t2 = s.b.new_tab(sp, "https://shelve-2.test/").unwrap();
        s.pages.attach_live(t1, s.b.tab_jar(t1));
        s.open_link_preview(Some(t1), "https://shelved-preview.test/", false, &mut tx);
        let sp_preview_key = s.link_preview.as_ref().unwrap().key;
        let tabs_snap = vec![s.b.tab(t1).cloned().unwrap(), s.b.tab(t2).cloned().unwrap()];
        let from_shelve = replay.borrow().sent.len();
        s.shelve_space_tabs(&tabs_snap);
        let sent = replay.borrow().sent[from_shelve..].to_vec();
        assert!(sent.iter().any(|c| matches!(c, Command::HoldTab { tab, .. } if *tab == t1.into())));
        assert!(sent.contains(&Command::CloseTab(sp_preview_key)), "shelving closes LinkPreview bound to shelved source_tab");
        assert!(s.link_preview.is_none());
        assert!(!s.pages.has_any_state(t1) && !s.pages.has_any_state(t2));
    }
}
