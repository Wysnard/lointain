//! App-side page lifecycle transitions, page-bound UI detachment, and ephemeral preview event
//! routing.
//!
//! Built directly on [`crate::pages::Pages`], this module is the single source of truth for
//! what happens when a tab's Chromium page:
//! - **Sleeps** ([`State::sleep_live_page`]): drops the live page record and sends
//!   `Command::CloseTab`, detaches tab-bound page popovers (`site_info`, `zoom_popover`,
//!   `nav_history`, `find`, `link_status`), clears owed visits and playback state, and preserves
//!   tab-lifetime state (`favicons`, `favicon_origin`, `hinted`, `audio` mute, `hover_preview`
//!   snapshot, `sleep` metadata).
//! - **Is held / set aside** ([`State::detach_for_hold`]): detaches tab-bound page popovers and
//!   owed visits, atomically extracts the live page record, closes immediately when broken or
//!   ending private browsing, or sends `Command::StopFinding` strictly before `Command::HoldTab`.
//! - **Is restored / swapped** ([`State::install_restored_page`], [`State::promote_preview_page`]):
//!   promotes a kept/preview Chromium page cleanly, replaces `Pages` atomically, resets sound,
//!   hover preview, favicons, sleep pending state, and detaches any stale tab-bound popovers.
//! - **Is rehomed across cookie jars** ([`State::rehome_pages`],
//!   [`State::rehome_tab_if_mismatched`]): tears down live pages whose jar no longer matches
//!   their Space (detaching stale popovers on visible tabs too) and recreates only in-view tabs
//!   while leaving background tabs asleep.
//! - **Is forgotten / closed for good** ([`State::forget_tab`],
//!   [`State::close_and_forget_tab`]): drops both page-lifetime and tab-lifetime state with zero
//!   leftover drift (preserving favicons iff `keep_icon`).
//! - **Is torn down on Private browsing end** ([`State::teardown_private_pages`]): closes any
//!   private `LinkPreview`, all live private tabs, and all held private pages strictly before
//!   sending `Command::EndPrivate`.
//! - **Routes ephemeral preview events** ([`State::on_preview_event`],
//!   [`State::dismiss_preview_by_key`]): handles `LinkPreview` and `QuickPreview` page metadata
//!   updates once via [`crate::link_preview::PreviewPageMut`] while preserving their intentional
//!   differences.

use lointain_core::url;
use lointain_core::{JarId, Tab, TabId};
use lointain_engine::{Command, Event, PageKey};
use rune::Tx;

use crate::link_preview::PreviewPageMut;
use crate::pages::LivePage;
use crate::state::State;

/// Metadata carried when promoting a held Chromium page back onto a tab (`held.rs`).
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
    // ---- shared page-bound UI detachment ----------------------------------------------------

    /// Detaches every UI surface bound to `id`'s *current live page* (`link_status`, `find`,
    /// `site_info`, `zoom_popover`, `nav_history`), while sparing popovers bound to other tabs,
    /// open `link_preview` overlays (which survive `rehome_pages` so promotion handles jar
    /// mismatches cleanly), and tab-lifetime state (`favicons`, `hinted`, `sleep`, `audio` mute,
    /// `hover_preview`).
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

    /// Restores focus after an in-app `LinkPreview` closes (either dismissed or self-closed),
    /// targeting its still-open `source_tab` in the active Space, else the active tab, or
    /// `Command::FocusUi` for native tabs and empty Spaces.
    pub(crate) fn restore_focus_after_link_preview(&mut self, source_tab: Option<TabId>) {
        let target = source_tab
            .filter(|id| self.b.tab(*id).is_some_and(|t| t.open && t.space == self.b.active_space))
            .or(self.b.current().active);
        match target {
            Some(id) if !self.is_native_tab(id) => self.engine.send(Command::FocusPage(id.into())),
            _ => self.engine.send(Command::FocusUi),
        }
    }

    /// Closes any active in-app `LinkPreview` whose `source_tab` is `id`. Called on close, hold,
    /// restore/swap, and forget transitions — deliberately NOT in `detach_page_ui` or
    /// `sleep_live_page`, because `rehome_pages` keeps an open `LinkPreview` alive so promotion
    /// handles the jar mismatch (`space_jars::a_preview_promoted_into_another_jar_opens_afresh`).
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

    // ---- 1. Sleep transition ----------------------------------------------------------------

    /// **Sleep transition**: drops `id`'s live Chromium page while keeping its sidebar row and
    /// tab-lifetime state (`favicons`, `favicon_origin`, `hinted`, `audio` mute, `hover_preview`
    /// snapshot, `sleep` metadata). Detaches tab-bound page popovers/find/link_status, clears
    /// owed history visits and active playback, and sends `Command::CloseTab`.
    ///
    /// Returns `false` (no-op) when `id` does not currently own a live Chromium page.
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
        crate::ipc::on_slept(self, id.0);
        if let Some(t) = self.b.tab_mut(id) {
            t.loading = false;
        }
        if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
            eprintln!("[sleep] tab={} asleep", id.0);
        }
        true
    }

    // ---- 2. Hold / Set aside departure ------------------------------------------------------

    /// **Hold / Set aside departure**: detaches tab-bound page popovers/find/link_status, clears
    /// owed history visits, and atomically takes `before.id`'s live page record.
    ///
    /// - If `before.id` has no live page, or is broken (`recovery`), or closed the last private
    ///   tab (`session_over`), sends `Command::CloseTab` immediately and returns `None`.
    /// - Otherwise sends `Command::StopFinding` strictly before the caller sends `Command::HoldTab`
    ///   and returns `Some(LivePage)`.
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

    /// **Close-or-hold departure**: holds `before`'s live page when `hold` is true, or detaches
    /// page UI and closes the Chromium page immediately when `had_page` is true (used by
    /// `close_for_good` after `Event::Closed` or transient download auto-close).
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

    // ---- 3. Restore / Swap & preview promotion transitions ----------------------------------

    /// **Restore / Swap transition**: installs a promoted kept Chromium page onto `id`, tearing
    /// down any residual live page and detaching stale tab-bound popovers (`site_info`,
    /// `zoom_popover`, `nav_history`, `find`, `link_status`), sending `Command::PromoteTab`,
    /// replacing `Pages` atomically, updating tab metadata/favicons, resetting `hover_preview`
    /// and pending `sleep`, restoring sound/mute, and invalidating `shown` when in view.
    pub(crate) fn install_restored_page(&mut self, id: TabId, r: RestoredPage) {
        // Defensive: every caller sets a newer page aside before this, so there is normally none;
        // still drop any lingering live page and always detach tab-bound page popovers so stale
        // zoom/site_info/nav_history/find/link_status never leak onto the restored page.
        let now = self.sleep.now();
        // A preview opened from the page replaced here goes with it, and so does one whose page
        // is out of view. A page coming back beside the preview's own leaves it open.
        self.close_link_preview_of_tab(id);
        self.close_link_preview_left_behind();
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

    /// **Preview promotion transition**: turns an ephemeral preview's live page (`from`) into tab
    /// `id`'s page when its cookie jar matches `id`'s Space jar; otherwise closes `from` and opens
    /// `url` afresh in `id`'s own jar.
    pub(crate) fn promote_preview_page(&mut self, from: PageKey, id: TabId, private: bool, jar: u64, url: &str, secure: bool) {
        let made_in = if private { None } else { Some(JarId(jar)) };
        if self.b.tab_jar(id) == made_in {
            self.note_page_jar(id, made_in);
            self.pages.set_secure(id, secure);
            self.engine.send(Command::PromoteTab { from, to: id.into() });
        } else {
            self.engine.send(Command::CloseTab(from));
            self.create_page(id, url::with_pdf_navpanes_hidden(url));
        }
        self.sleep.woke(id);
        self.sync_tab_audio_mute(id);
    }

    // ---- 4. Rehome transition ---------------------------------------------------------------

    /// **Rehome transition**, after tabs move between Spaces (a drop, the bar's "Move tab to", an
    /// Undo): tears down every live page whose cookie jar no longer matches its
    /// tab's Space jar (detaching stale tab-bound popovers on both visible and background tabs,
    /// leaving background tabs asleep), and immediately recreates and focuses any rehomed tabs
    /// currently in view (active tab + split partner) in their new jar. Returns the rehomed count.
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

    /// Defensive single-tab rehome check before showing `id`: if `id` holds a live page from a
    /// different cookie jar, tears it down cleanly so `ensure_engine_tab` recreates it in the
    /// right jar.
    pub(crate) fn rehome_tab_if_mismatched(&mut self, id: TabId) {
        if self.pages.jar(id).is_some_and(|jar| jar != self.b.tab_jar(id)) {
            let now = self.sleep.now();
            self.sleep_live_page(id, now);
        }
    }

    // ---- 5. Forget / Close transitions ------------------------------------------------------

    /// **Forget / Close transition**: drops all page-lifetime (`Pages`) and tab-lifetime state
    /// for `id` (`favicons`, `favicon_origin` unless `keep_icon`, `hinted`, tab-scoped toasts,
    /// `hovered`, `focused_tab`, `tab_menu`, tab-bound page popovers, `nav_history` private icons,
    /// `hover_preview`, `sleep`, `audio`, and owed visits) with zero leftover drift.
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
        crate::ipc::on_closed(self, id.0);
    }

    /// **Immediate close + forget transition**: closes `id`'s live Chromium page (if present,
    /// without holding it) and clears all page- and tab-lifetime state via
    /// [`Self::forget_tab`].
    pub(crate) fn close_and_forget_tab(&mut self, id: TabId, keep_icon: bool) {
        if self.pages.take_live(id).is_some() {
            self.engine.send(Command::CloseTab(id.into()));
        }
        self.forget_tab(id, keep_icon);
    }

    /// **Space-shelve transition**: holds every live page of a shelved Space in slot order (so
    /// typed text comes back with the Space) and forgets every tab's runtime state.
    pub(crate) fn shelve_space_tabs(&mut self, tabs: &[Tab]) {
        for (slot, tab) in tabs.iter().enumerate() {
            if self.pages.is_live(tab.id) {
                self.hold_or_close(tab, slot);
            }
            self.forget_tab(tab.id, false);
        }
    }

    /// Records a whitelisted renderer crash detail against the session's failure log (silent while
    /// private browsing is active). Shared by regular tabs and live ephemeral previews.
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

    // ---- 6. Private teardown transition -----------------------------------------------------

    /// **Private teardown transition**: closes every private Chromium page — active private
    /// `LinkPreview`, every live private tab in `closed`, and every held private page — strictly
    /// BEFORE sending `Command::EndPrivate`, while clearing private hover/audio/nav-history state
    /// and leaving all normal-space tabs, held pages, and `QuickPreview` intact.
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

    // ---- 7. Unified ephemeral preview event routing -----------------------------------------

    fn preview_page_mut(&mut self, key: PageKey) -> Option<PreviewPageMut<'_>> {
        if let Some(p) = self.link_preview.as_mut().filter(|p| p.key == key) {
            return Some(p.page_mut());
        }
        if let Some(q) = self.quick_preview.as_mut().filter(|q| q.key == key) {
            return Some(q.page_mut());
        }
        None
    }

    fn has_live_preview(&self, key: PageKey) -> bool {
        self.link_preview.as_ref().is_some_and(|p| p.key == key)
            || self.quick_preview.as_ref().is_some_and(|q| q.key == key)
    }

    /// Dismisses whichever ephemeral preview (`LinkPreview` or `QuickPreview`) owns `key`,
    /// preserving `LinkPreview`'s source-tab focus restoration vs `QuickPreview`'s standalone
    /// window close.
    pub(crate) fn dismiss_preview_by_key(&mut self, key: PageKey, tx: &mut Tx) -> bool {
        if self.link_preview.as_ref().is_some_and(|p| p.key == key) {
            return self.dismiss_link_preview(tx);
        }
        if self.quick_preview.as_ref().is_some_and(|q| q.key == key) {
            return self.dismiss_quick_preview(tx);
        }
        false
    }

    /// Routes ephemeral preview-page engine events (`LinkPreview` and `QuickPreview`) in one
    /// place while preserving their intentional differences:
    /// - Shared metadata updates (`Url`, `Title`, `Loading`, `Loaded`, `LoadFailed`, `Crashed`)
    ///   mutate through [`PreviewPageMut`].
    /// - `CrashedDetail` records a crash report only for a currently live preview.
    /// - `Closed` clears the matching preview and hides its window (`LinkPreview` also restores
    ///   focus via [`Self::restore_focus_after_link_preview`], matching `dismiss_link_preview`;
    ///   `QuickPreview` is standalone).
    /// - `PageFocused` is absorbed silently so preview focus never disrupts the main window.
    ///
    /// Returns `Some(redraw)` for every per-page event targeting a preview key (live or stale),
    /// and `None` for regular tabs and passthrough events (`OpenTab`, `Download`,
    /// `PageContextMenu`, `LinkPreviewEscape`, etc.).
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
                if *p.url != u && !u.is_empty() && !u.starts_with("chrome-error:") && !url::is_internal(&u) {
                    *p.url = u;
                    *p.failed = false;
                    return Some(true);
                }
                Some(false)
            }
            E::Title(_, title) => {
                let Some(p) = self.preview_page_mut(key) else { return Some(false) };
                if *p.title != *title {
                    *p.title = title.clone();
                    return Some(true);
                }
                Some(false)
            }
            E::Loading { loading, secure, .. } => {
                let Some(p) = self.preview_page_mut(key) else { return Some(false) };
                let changed = *p.loading != *loading || *p.secure != *secure;
                *p.loading = *loading;
                *p.secure = *secure;
                Some(changed)
            }
            E::Loaded(_) => {
                if let Some(p) = self.preview_page_mut(key) {
                    *p.failed = false;
                }
                Some(false)
            }
            E::LoadFailed(_, _) | E::Crashed(_) => {
                let Some(p) = self.preview_page_mut(key) else { return Some(false) };
                *p.loading = false;
                *p.failed = true;
                Some(true)
            }
            E::CrashedDetail { status, code, .. } => {
                if self.has_live_preview(key) {
                    self.record_page_crash(status, *code);
                }
                Some(false)
            }
            E::Closed(_) => {
                if let Some(preview) = self.link_preview.take_if(|p| p.key == key) {
                    self.hide_preview_overlay();
                    self.restore_focus_after_link_preview(preview.source_tab);
                    return Some(true);
                }
                if self.quick_preview.as_ref().is_some_and(|q| q.key == key) {
                    self.quick_preview = None;
                    self.hide_quick_window();
                    return Some(true);
                }
                Some(false)
            }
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
        s.site_info = Some(crate::site_info::SiteInfo {
            tab,
            origin: "https://example.test".into(),
            url: "https://example.test/page".into(),
            host: "example.test".into(),
            private: false,
            secure: true,
            req: 1,
            step: crate::site_info::Step::Overview,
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
        s.link_status.active = Some(crate::link_status::ActiveStatus {
            tab,
            raw_url: "https://hover.test/".into(),
            formatted: lointain_core::link_status::format_link_url("https://hover.test/").unwrap(),
            dodge_right: false,
        });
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
        assert_eq!((lp.url.as_str(), lp.title.as_str(), lp.loading, lp.secure, lp.failed), ("https://lp.test/doc.pdf", "lp title", false, true, true));
        let qp = s.quick_preview.as_ref().unwrap();
        assert_eq!((qp.url.as_str(), qp.title.as_str(), qp.loading, qp.secure, qp.failed), ("https://qp.test/doc.pdf", "qp title", false, true, true));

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
        // focus via `restore_focus_after_link_preview`, matching `dismiss_link_preview` (including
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
        seed_popovers(&mut s, t);

        let from_key = lointain_engine::PageKey::Held(HeldPage(7));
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

        // Fallback branch: even when NO live page is currently attached (e.g. `set_newer_page_aside`
        // already took the live page), `install_restored_page` still detaches any tab-bound popovers
        // and closes any LinkPreview opened from `t`.
        let mut tx = Tx::default();
        s.pages.take_live(t);
        assert!(!s.pages.is_live(t));
        seed_popovers(&mut s, t);
        s.open_link_preview(Some(t), "https://over-swapped.test/", false, &mut tx);
        let lp_key = s.link_preview.as_ref().unwrap().key;
        // Re-seed popovers after `open_link_preview` (which dismisses site_info/zoom).
        seed_popovers(&mut s, t);
        let from2 = replay.borrow().sent.len();
        s.install_restored_page(
            t,
            RestoredPage {
                from: lointain_engine::PageKey::Held(HeldPage(8)),
                page: LivePage::restored(s.b.tab_jar(t), None, None, None),
                url: "https://restored.test/second".into(),
                title: "Restored 2".into(),
                loading: false,
                icon: None,
                icon_origin: None,
                sound: crate::audio::TabSound::default(),
            },
        );
        let sent2 = replay.borrow().sent[from2..].to_vec();
        assert!(sent2.contains(&Command::CloseTab(lp_key)), "restored page swap closes LinkPreview: {sent2:?}");
        assert!(!sent2.contains(&Command::CloseTab(t.into())), "no live page -> no spurious CloseTab(t)");
        assert!(s.link_preview.is_none());
        assert!(s.site_info.is_none() && s.zoom_popover.is_none() && s.nav_history.open.is_none());
        assert!(s.find.tab.is_none() && s.link_status.active.is_none());
    }

    #[test]
    fn rehome_close_forget_and_teardown_private_enforce_lifecycle_invariants() {
        let (mut s, replay) = test_state();
        let work = s.b.spaces[1].id;
        let work_jar = s.b.space_jar(work).unwrap();
        s.b.switch_space(work).unwrap();
        let vis = s.b.new_tab(work, "https://vis.test/").unwrap();
        let bg = s.b.new_tab(work, "https://bg.test/").unwrap();
        s.b.select_tab(vis).unwrap();
        // Seed both as living in JarId::ORIGINAL while residing in Work (`work_jar`).
        s.pages.attach_live(vis, Some(JarId::ORIGINAL));
        s.pages.attach_live(bg, Some(JarId::ORIGINAL));
        seed_popovers(&mut s, vis);

        let from = replay.borrow().sent.len();
        assert_eq!(s.rehome_pages(), 2);
        let sent = replay.borrow().sent[from..].to_vec();
        assert!(sent.contains(&Command::CloseTab(vis.into())) && sent.contains(&Command::CloseTab(bg.into())));
        assert!(sent.contains(&Command::CreateTab { tab: vis.into(), url: "https://vis.test/".into(), jar: work_jar.0 }));
        assert!(sent.contains(&Command::FocusPage(vis.into())));
        assert!(!sent.iter().any(|c| matches!(c, Command::CreateTab { tab, .. } if *tab == bg.into())));
        assert!(s.pages.is_live(vis) && !s.pages.is_live(bg));
        assert!(s.site_info.is_none() && s.zoom_popover.is_none() && s.nav_history.open.is_none());
        assert!(s.find.tab.is_none() && s.link_status.active.is_none());

        // `close_and_forget_tab` closes live page, clears tab toast and maps, honors `keep_icon`.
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

        // `teardown_private_pages` closes private preview, live private tabs, and held private
        // pages strictly before `Command::EndPrivate`, sparing normal QuickPreview.
        let mut tx = Tx::default();
        s.open_quick_preview("https://normal-quick.test/", &mut tx);
        let qp_key = s.quick_preview.as_ref().unwrap().key;
        s.open_private();
        let p_sp = s.b.active_space;
        let p1 = s.b.new_tab(p_sp, "https://p1.test/").unwrap();
        let p2 = s.b.new_tab(p_sp, "https://p2.test/").unwrap();
        s.pages.attach_live(p1, None);
        s.pages.attach_live(p2, None);
        let p2_tab = s.b.tab(p2).cloned().unwrap();
        let _ = s.b.close_page(p2);
        let held_key = s.hold_or_close(&p2_tab, 0).expect("private tab held while p1 remains");
        // Open a private LinkPreview with `source_tab: None` (not tied to `p1`), so only the
        // explicit private-preview teardown step closes it before `EndPrivate`.
        s.open_link_preview(None, "https://p-preview.test/", true, &mut tx);
        let pp_key = s.link_preview.as_ref().unwrap().key;

        let from = replay.borrow().sent.len();
        s.teardown_private_pages(&[p1]);
        let sent = replay.borrow().sent[from..].to_vec();
        let pos = |c: &Command| sent.iter().position(|x| x == c).unwrap_or_else(|| panic!("{c:?} missing in {sent:?}"));
        let end_at = pos(&Command::EndPrivate);
        assert!(pos(&Command::CloseTab(pp_key)) < end_at);
        assert!(pos(&Command::CloseTab(p1.into())) < end_at);
        assert!(pos(&Command::CloseTab(held_key.into())) < end_at);
        assert!(!sent.contains(&Command::CloseTab(qp_key)), "normal QuickPreview spared");
        assert!(s.link_preview.is_none() && s.quick_preview.is_some());
        assert!(s.held.is_empty());
    }

    #[test]
    fn dismiss_preview_by_key_and_crashed_detail_preserve_differences() {
        let (mut s, replay) = test_state();
        s.bar_inline = true;
        let sp = s.b.active_space;
        let tab = s.b.new_tab(sp, "https://origin.test/").unwrap();
        s.pages.attach_live(tab, s.b.tab_jar(tab));
        let mut tx = Tx::default();

        // Unknown / stale preview key returns false and records no crash failure.
        let stale_key = lointain_engine::PageKey::Preview(99);
        assert!(!s.dismiss_preview_by_key(stale_key, &mut tx));
        assert_eq!(
            s.on_preview_event(&Event::CrashedDetail { tab: stale_key, status: "crashed".into(), code: 11, error: String::new() }),
            Some(false)
        );
        crate::report::open_feedback(&mut s, &mut tx);
        assert!(
            !s.reports.card.as_ref().unwrap().report().text.contains("RECENT FAILURES"),
            "stale preview CrashedDetail must not record a failure"
        );
        s.reports.card = None;

        // Live preview CrashedDetail records a whitelisted PageCrashed failure.
        s.open_link_preview(Some(tab), "https://lp.test/", false, &mut tx);
        let lp_key = s.link_preview.as_ref().unwrap().key;
        assert_eq!(
            s.on_preview_event(&Event::CrashedDetail { tab: lp_key, status: "crashed".into(), code: 11, error: String::new() }),
            Some(false)
        );
        crate::report::open_feedback(&mut s, &mut tx);
        assert!(
            s.reports.card.as_ref().unwrap().report().text.contains("RECENT FAILURES"),
            "live preview CrashedDetail must record a failure"
        );

        // `dismiss_preview_by_key` restores source-tab focus for LinkPreview and hides QuickPreview's
        // host window without refocusing the main browser page.
        s.open_quick_preview("https://qp.test/", &mut tx);
        let qp_key = s.quick_preview.as_ref().unwrap().key;
        s.quick_cef_rect = Some((7, qp_key, [0.0, 44.0, 560.0, 636.0]));
        let from_qp = replay.borrow().sent.len();
        let host_before_qp = replay.borrow().host.len();
        assert!(s.dismiss_preview_by_key(qp_key, &mut tx));
        assert!(s.quick_preview.is_none() && s.quick_cef_rect.is_none());
        assert_eq!(replay.borrow().sent[from_qp..], vec![Command::CloseTab(qp_key)]);
        assert!(
            replay.borrow().host[host_before_qp..]
                .iter()
                .any(|h| matches!(h, lointain_engine::seam::Host::ShowPreview { host_window: 7, tab: None, .. })),
            "close_quick_preview_quiet must hide the quick preview CEF host window"
        );

        let from_lp = replay.borrow().sent.len();
        assert!(s.dismiss_preview_by_key(lp_key, &mut tx));
        assert!(s.link_preview.is_none());
        assert_eq!(replay.borrow().sent[from_lp..], vec![Command::CloseTab(lp_key), Command::FocusPage(tab.into())]);

        // `shelve_space_tabs` holds live pages in slot order, forgets non-live tabs, and closes
        // any LinkPreview whose `source_tab` was shelved.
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
