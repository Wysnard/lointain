use super::*;

impl State {
    // ---- engine events ----------------------------------------------------------------------

    pub fn on_engine(&mut self, e: engine::Event, tx: &mut Tx) -> bool {
        let prev_origin = std::mem::replace(&mut self.surface_origin, crate::surfaces::OpenOrigin::ChromiumEvent);
        let dirty = (|| -> bool {
        use engine::Event as E;
        // Chromium's hidden extension manager page is no tab: its events go to the bridge. Nor is
        // the page that clears Chromium's history.
        let page = match &e {
            E::Url(k, _) | E::Title(k, _) | E::Favicon(k, _) | E::LoadFailed(k, _) | E::Crashed(k) | E::Closed(k) | E::PageFocused(k) => *k,
            E::Loading { tab, .. } | E::CdpResult { tab, .. } | E::CrashedDetail { tab, .. } => *tab,
            _ => 0,
        };
        if page == engine::MANAGER {
            return crate::ext_bridge::on_event(self, &e);
        }
        if page == engine::SWEEPER {
            return crate::history_sweep::on_event(self, &e);
        }
        // Nor the one that brings the first Space's extensions to another.
        if page == engine::MIRROR {
            return crate::ext_mirror::on_event(self, &e);
        }
        // Nor is a closed tab's page, waiting to come back. Only an open shelf shows what it says.
        if self.on_held_event(&e) {
            return self.on_shelf() && matches!(e, E::Busy { .. });
        }
        match e {
            E::Ready => {
                // Chromium's start-up may install its own link handler: take it back.
                self.engine.host(Host::ListenForUrls);
                self.engine_live = true;
                self.apply_scheme();
                if let Some(t) = self.b.current().active {
                    self.ensure_engine_tab(t);
                }
            }
            E::Url(k, u) => {
                let u = url::strip_pdf_navpanes(&u);
                if let Some(p) = &mut self.link_preview
                    && p.key == k
                {
                    if p.url != u && !u.is_empty() && !u.starts_with("chrome-error:") && !url::is_internal(&u) {
                        p.url = u;
                        p.failed = false;
                        return true;
                    }
                    return false;
                }
                if let Some(q) = &mut self.quick_preview
                    && q.key == k
                {
                    if q.url != u && !u.is_empty() && !u.starts_with("chrome-error:") && !url::is_internal(&u) {
                        q.url = u;
                        q.failed = false;
                        return true;
                    }
                    return false;
                }
                let id = TabId(k);
                if !self.has_live_page(id) {
                    return false;
                }
                if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) { // sweep: allow, debug logging only
                    eprintln!("[url] tab={k} {u}");
                }
                self.pages.clear_pending(id);
                // A page that lands on Chromium's extension manager (an extension sending its
                // tab there) gives way to Settings → Extensions: Chromium's page never shows.
                let to_manager = self.b.tab(id).is_some().then(|| lointain_core::ext_manage::manager_page(&u)).flatten();
                if let Some(target) = to_manager {
                    let was_active = self.b.current().active == Some(id);
                    self.close_for_good(id);
                    if was_active {
                        self.open_manager_page(&target);
                    }
                    return true;
                }
                // Bound first, so the event sweep can turn each guard round.
                let menu_on_tab = self.nav_history.open.as_ref().is_some_and(|m| m.tab == id)
                    || self.nav_history.pending_open.as_ref().is_some_and(|p| p.tab == id);
                if menu_on_tab {
                    self.close_nav_history();
                }
                let left_failed_page = !u.is_empty()
                    && !u.starts_with("chrome-error:")
                    && self.pages.recovery(id).is_some_and(|r| !r.url.is_empty() && !crate::recovery::urls_match(&r.url, &u));
                if left_failed_page {
                    self.pages.clear_recovery(id);
                }
                if let Some(t) = self.b.tab_mut(id)
                    && t.url != u
                {
                    let old_host = url::host(&t.url);
                    let new_host = url::host(&u);
                    // Another site: the last one's icon no longer belongs to this tab.
                    if old_host != new_host {
                        self.favicons.remove(&id);
                        self.favicon_origin.remove(&id);
                    }
                    t.url = u.clone();
                    self.hover_preview.on_tab_navigated(id);
                    self.copy_hint.dismiss();
                    self.link_status.clear_tab(id);
                    self.on_tab_audio_navigated(id, old_host.as_deref(), new_host.as_deref());
                    // The address of Chromium's page about a failed load: nothing was visited yet.
                    if self.is_failed(id) {
                        self.visit_owed(id);
                    } else if !self.b.is_private(id) {
                        self.visit_landed(id, &u);
                    }
                    self.dirty = true;
                } else if !self.is_failed(id) {
                    self.visit_arrived(id);
                }
                self.sync_site_info_on_navigation(id, &u);
            }
            E::Title(k, title) => {
                if !title.is_empty() {
                    self.pages.take_transient_download(TabId(k));
                }
                if let Some(p) = &mut self.link_preview
                    && p.key == k
                {
                    if p.title != title {
                        p.title = title;
                        return true;
                    }
                    return false;
                }
                if let Some(q) = &mut self.quick_preview
                    && q.key == k
                {
                    if q.title != title {
                        q.title = title;
                        return true;
                    }
                    return false;
                }
                let id = TabId(k);
                if !self.has_live_page(id) {
                    return false;
                }
                // Pages repeat their title (players, feeds, chat counters): the same one again
                // changes nothing, so it costs no redraw and no session save.
                // A new address keeps the last page's title until this news: history must
                // still get it for the new address.
                let kept_out = self.b.is_private(id) || self.is_failed(id);
                if self.b.tab(id).is_some_and(|t| t.title == title && (kept_out || session::titled(&self.history, &t.url, &title))) {
                    return false;
                }
                if let Some(t) = self.b.tab_mut(id) {
                    t.title = title.clone();
                    if t.saved_url.is_some() && !t.is_away() && t.saved_title.is_none() && !title.trim().is_empty() {
                        t.saved_title = Some(title.clone());
                    }
                    let u = t.url.clone();
                    if !kept_out {
                        self.retitle_history(id, &u, &title);
                    }
                    self.dirty = true;
                }
            }
            E::Loading { tab, loading, back, forward, secure } => {
                if let Some(p) = &mut self.link_preview
                    && p.key == tab
                {
                    let changed = p.loading != loading || p.secure != secure;
                    p.loading = loading;
                    p.secure = secure;
                    return changed;
                }
                if let Some(q) = &mut self.quick_preview
                    && q.key == tab
                {
                    let changed = q.loading != loading || q.secure != secure;
                    q.loading = loading;
                    q.secure = secure;
                    return changed;
                }
                let id = TabId(tab);
                if !self.has_live_page(id) {
                    return false;
                }
                let cleared_toast = if loading {
                    self.toast.clear_source(lointain_core::toast::ToastSource::Tab(tab))
                } else {
                    self.toast.clear_source(lointain_core::toast::ToastSource::Keychain)
                };
                let cleared_status = if loading { self.link_status.clear_tab(id) } else { false };
                if !loading {
                    self.visit_loaded(id);
                }
                // The same state again (pages report it on every frame load and history push)
                // changes nothing on screen.
                let meta = self.pages.meta(id);
                let unchanged = !cleared_toast
                    && !cleared_status
                    && self.b.tab(id).is_some_and(|t| t.loading == loading)
                    && meta.and_then(|m| m.nav).is_some_and(|n| n.back == back && n.forward == forward)
                    && meta.and_then(|m| m.secure) == Some(secure)
                    && (loading || meta.is_none_or(|m| m.pending.is_none()))
                    && !(!loading && meta.and_then(|m| m.recovery.as_ref()).is_some_and(|r| r.retrying))
                    && !(loading && self.nothing_loaded && self.first_load.is_none());
                if let Some(t) = self.b.tab_mut(id) {
                    t.loading = loading;
                }
                crate::ipc::on_loading(self, tab, loading);
                if unchanged {
                    return false;
                }
                if !loading
                    && let Some(r) = self.pages.recovery_mut(id)
                {
                    r.retrying = false;
                }
                if loading { // sweep: allow, thumbnail cache invalidation only; tested in hover_preview integration suite
                    self.hover_preview.on_tab_navigated(id);
                }

                if !loading {
                    // The load ended without taking the typed address (a download, say).
                    self.pages.clear_pending(id);
                    // A background tab that finished loading can now be evaluated by the awake-tab cap.
                    self.sleep.mark_stale();
                    let menu_on_tab = self.nav_history.open.as_ref().is_some_and(|m| m.tab == id)
                        || self.nav_history.pending_open.as_ref().is_some_and(|p| p.tab == id);
                    if menu_on_tab {
                        self.close_nav_history();
                    }
                }
                self.pages.set_secure(id, secure);
                self.sync_site_info_security(id, secure);
                if loading && self.nothing_loaded && self.first_load.is_none() {
                    self.first_load = Some(std::time::Instant::now());
                } else if !loading {
                    self.nothing_loaded = false;
                    self.first_load = None;
                }
                self.pages.set_nav(id, Nav { back, forward });
                // A load, or no more history its way, leaves this tab's back/forward menu stale.
                let menu_stale = self.nav_history.open.as_ref().is_some_and(|m| {
                    m.tab == id
                        && (loading
                            || matches!(m.dir, crate::nav_history::NavDirection::Back) && !back
                            || matches!(m.dir, crate::nav_history::NavDirection::Forward) && !forward)
                });
                if menu_stale {
                    self.close_nav_history();
                }
                // Chrome-style CEF does not report favicon URLs, so fetch the site's
                // /favicon.ico once per origin after a load.
                if !loading
                    && let Some(origin) = self.b.tab(id).and_then(|t| origin(&t.url))
                    && self.favicon_origin.get(&id) != Some(&origin)
                {
                    self.engine.send(Command::FetchFavicon { tab, url: format!("{origin}/favicon.ico") });
                    self.favicon_origin.insert(id, origin);
                }
            }
            E::Favicon(k, u) => {
                if !self.has_live_page(TabId(k)) {
                    return false;
                }
                self.engine.send(Command::FetchFavicon { tab: k, url: u });
            }
            E::FaviconRgba(k, w, h, rgba) => {
                // A private page's icon is drawn, never kept: no file, no icon for its site.
                let id = TabId(k);
                if !self.has_live_page(id) {
                    return false;
                }
                let host = self.b.tab(id).and_then(|t| url::host(&t.url));
                let private = self.b.is_private(id);
                if !private
                    && let Some(host) = host.as_deref()
                    && let Some(existing) = self.host_icons.get(host)
                    && existing.with_rgba(|ew, eh, eb| ew == w && eh == h && eb == rgba.as_slice()) == Some(true)
                {
                    let unchanged_tab = self.favicons.get(&id).is_some_and(|cur| cur.signature() == existing.signature());
                    self.favicons.insert(id, existing.clone());
                    return !unchanged_tab;
                }
                let px = if !private && let Some(host) = host {
                    let shared: std::sync::Arc<[u8]> = std::sync::Arc::from(rgba);
                    let px = rune::Pixels::from_shared(w, h, shared.clone());
                    if let Some(saver) = &self.saver {
                        saver.save_icon(host.clone(), w, h, shared);
                    } else {
                        crate::files::save_icon(&self.dir, &host, w, h, &shared);
                    }
                    self.host_icons.insert(host, px.clone());
                    px
                } else {
                    let px = rune::Pixels::from_rgba(w, h, rgba);
                    if let Some(host) = host {
                        let clean = host.strip_prefix("www.").unwrap_or(&host).to_string();
                        self.nav_history.record_private_icon(id, clean, px.clone());
                    }
                    px
                };
                self.favicons.insert(id, px);
            }
            E::OpenTab { from, url, foreground, private } => {
                // Web pages cannot open Lointain's internal `lointain://` tabs.
                if url::is_internal(&url) {
                    return false;
                }
                // An extension's or Chromium's "manage extensions" (an install's bubble, an
                // extension's own link) opens Settings → Extensions, never Chromium's page.
                if let Some(target) = lointain_core::ext_manage::manager_page(&url) {
                    if foreground {
                        self.open_manager_page(&target);
                    }
                    return true;
                }
                // Placed by the profile the asking page runs in (Chromium says), never by the
                // space on screen: a private popup's link stays private, a normal page's stays
                // normal. A private page asking after private browsing ended gets nothing.
                let opener = self.b.tab(TabId(from)).map(|t| t.space).filter(|sp| self.b.space(*sp).is_some_and(|sp| sp.private == private));
                let space = if private {
                    opener.or(self.b.private_space())
                } else {
                    opener
                        .or(Some(self.b.active_space).filter(|_| !self.b.in_private()))
                        .or(self.b.private_return)
                        .or_else(|| self.b.spaces.iter().find(|sp| !sp.private).map(|sp| sp.id))
                };
                let Some(space) = space else {
                    eprintln!("lointain: a private page asked for a tab after private browsing ended; dropped");
                    return false;
                };
                let clean = url::strip_pdf_navpanes(&url);
                // A page in an agent's running folder, out of the person's view, opens its tabs
                // into that folder, out of view, as the agent's own tabs open: the person keeps
                // their tab and space, and the agent can drive (or hand back) what its page
                // opened. A tab the person is looking at is theirs to click in: what they open
                // from it goes where anything they open goes.
                let watched = crate::sleep::in_view(self).contains(&Some(TabId(from)));
                let agent_folder = self
                    .b
                    .space(space)
                    .and_then(|sp| sp.folder_of(TabId(from)))
                    .filter(|f| f.agent_running() && !watched)
                    .map(|f| (f.id, f.tabs.len()))
                    .or_else(|| {
                        let fid = crate::agent_task::run_of(self, TabId(from))?;
                        (!watched && self.runs.owns(fid) && self.b.folder_space(fid) == Some(space)).then(|| (fid, self.runs.tabs_of(fid).count()))
                    });
                if let Some((fid, held)) = agent_folder {
                    if held < lointain_core::agent_run::MAX_RUN_TABS
                        && lointain_core::agent_run::may_visit(&clean)
                        && let Ok(id) = self.b.new_tab_in_folder(space, fid, &clean)
                    {
                        // Its page opened it: the run's own.
                        self.runs.opened(fid, id);
                        crate::agent_task::block(self, id, fid);
                        self.ensure_engine_tab(id);
                        self.dirty = true;
                        return true;
                    }
                    return false;
                }
                let before = self.b.current().active;
                // Opened by a run's page the person is looking at: theirs to keep, but it saves
                // nothing while the run goes.
                let run = crate::agent_task::run_of(self, TabId(from));
                if let Ok(id) = self.b.new_tab(space, &clean) {
                    if let Some(fid) = run {
                        crate::agent_task::block(self, id, fid);
                    }
                    self.ensure_engine_tab(id);
                    self.pages.mark_transient_download(id);
                    if foreground && space == self.b.active_space {
                        self.close_site_info();
                        self.close_zoom_popover();
                    } else if !foreground && let Some(b) = before {
                        let _ = self.b.select_tab(b);
                    }
                    self.dirty = true;
                }
            }
            E::Shortcut(s) => self.shortcut(&s, tx),
            E::PopoverClosed => self.popover = None,
            E::DownloadRefused { tab } => crate::agent_task::refused(self, TabId(tab)),
            E::Download(d) => {
                // Chromium may deliver a final update after End Private cleared the list.
                if d.private && self.b.private_space().is_none() {
                    return false;
                }
                crate::downloads::on_event(self, d);
            }
            E::CdpResult { id, tab, ok, result } => {
                if let Some(changed) = crate::page_ground::on_cdp_result(self, id, ok, &result) {
                    return changed;
                }
                let snapshot = crate::hover_preview::on_cdp_result(self, id, TabId(tab), ok, &result);
                // A tab on its way to sleep was waiting for this picture of its page.
                let slept = crate::sleep::on_snapshot(self, id, ok, result.len(), tx.clock());
                if let Some(changed) = snapshot {
                    return changed || slept;
                }
                crate::ipc::on_cdp_result(self, id, ok, &result);
                return slept;
            }
            E::SitePermissions { tab, origin, req, permissions, error } => {
                return self.on_site_permissions(tab, &origin, req, permissions, error);
            }
            E::SiteCookies { tab, origin, req, count } => {
                return self.on_site_cookies(tab, &origin, req, count);
            }
            E::SiteStorage { tab, origin, req, bytes } => {
                return self.on_site_storage(tab, &origin, req, bytes);
            }
            E::SiteDataCleared { tab, origin, req, ok, cookies_deleted, storage_cleared, error } => {
                return self.on_site_data_cleared(tab, &origin, req, ok, cookies_deleted, storage_cleared, error);
            }
            E::Found { tab, count, active, last } => crate::find::on_found(self, tab, count, active, last),
            E::PageFocused(k) => {
                if engine::is_preview_key(k) {
                    return false;
                }
                if self.engine.page_is_key(k) && crate::sidebar_keys::page_took_keys(self, tx) {
                    return false;
                }
                if !self.bar.open && self.tab_menu.is_none() && self.page_menu.is_none() && self.engine.page_is_key(k) && (crate::agent_pill::page_took_keys(self, tx) || crate::report::page_took_keys(self, tx)) {
                    return true;
                }
                // The bar covers the page, so a page taking focus while it is open is Chromium
                // grabbing it for a load: let the bar settle it (take it back or close).
                if self.bar.open && self.bar.blurred.is_none() && self.engine.page_is_key(k) {
                    self.bar.blurred = Some(f64::NAN);
                    tx.wake_after(std::time::Duration::ZERO);
                } else if let Some(m) = &mut self.tab_menu && m.blurred.is_none() && self.engine.page_is_key(k) {
                    m.blurred = Some(f64::NAN);
                    tx.wake_after(std::time::Duration::ZERO);
                } else if let Some(m) = &mut self.page_menu && m.blurred.is_none() && self.engine.page_is_key(k) {
                    m.blurred = Some(f64::NAN);
                    tx.wake_after(std::time::Duration::ZERO);
                } else if !self.bar.open && self.tab_menu.is_none() && self.page_menu.is_none() && self.engine.page_is_key(k) {
                    // Only dismiss peek when the pointer is outside the peeking card: programmatic
                    // `FocusPage` calls from sidebar controls (e.g. clicking a Space dot or closing
                    // a tab) must keep peek open while the pointer remains on the sidebar.
                    let dismissed_peek = !self.peek.in_card && self.peek.hide_now();
                    let dismissed_hover = self.hover_preview.dismiss_hard();
                    let dismissed_copy_hint = self.copy_hint.dismiss_clear_interaction();
                    let cleared_focus = self.focused_tab.take().is_some();
                    self.close_appearance_picker();
                    let closed_site = self.close_site_info();
                    let closed_zoom = self.close_zoom_popover();
                    // A click in the other page of a split: it takes the keys and the sidebar.
                    // Only when its window has them: Chromium also focuses a page it has just
                    // made (a restored split's second page), which must not take them.
                    return self.page_focused(TabId(k))
                        || closed_site
                        || closed_zoom
                        || cleared_focus
                        || dismissed_hover
                        || dismissed_copy_hint
                        || dismissed_peek;
                } else {
                    // Chromium's focus news alone changes nothing on screen: no redraw.
                    return false;
                }
            }
            E::Crashed(k) => {
                if let Some(p) = &mut self.link_preview
                    && p.key == k
                {
                    p.loading = false;
                    p.failed = true;
                    return true;
                }
                if let Some(q) = &mut self.quick_preview
                    && q.key == k
                {
                    q.loading = false;
                    q.failed = true;
                    return true;
                }
                let id = TabId(k);
                if !self.has_live_page(id) {
                    return false;
                }
                self.hover_preview.on_tab_navigated(id);
                self.audio.on_tab_crashed(id);
                self.toast.clear_source(lointain_core::toast::ToastSource::Tab(k));
                if self.site_info.as_ref().is_some_and(|i| i.tab == id) {
                    self.close_site_info();
                }
                if self.zoom_popover.as_ref().is_some_and(|p| p.tab == id) {
                    self.close_zoom_popover();
                }
                if let Some(t) = self.b.tab_mut(id) {
                    let url = t.url.clone();
                    t.loading = false;
                    let mut next = crate::recovery::RecoveryState::crashed(url);
                    if let Some(prev) = self.pages.recovery(id) {
                        next.details_open = prev.details_open;
                    }
                    self.pages.set_recovery(id, next);
                }
                crate::ipc::on_crashed(self, k);
            }
            E::CrashedDetail { tab, status, code, error } => {
                let id = TabId(tab);
                let live_tab = self.has_live_page(id);
                let live_preview = self.link_preview.as_ref().is_some_and(|p| p.key == tab)
                    || self.quick_preview.as_ref().is_some_and(|q| q.key == tab);
                if !live_tab && !live_preview {
                    return false;
                }
                let private = self.b.private_space().is_some();
                self.reports.record_failure(
                    private,
                    lointain_core::report::Failure::PageCrashed {
                        status: lointain_core::report::known_page_status(&status),
                        code: (code != 0).then_some(code),
                    },
                );
                if live_tab
                    && let Some(rec) = self.pages.recovery_mut(id)
                {
                    return rec.apply_crash_detail(&status, code, &error);
                }
                return false;
            }
            E::Loaded(k) => {
                self.pages.take_transient_download(TabId(k));
                if let Some(p) = &mut self.link_preview
                    && p.key == k
                {
                    p.failed = false;
                    return false;
                }
                if let Some(q) = &mut self.quick_preview
                    && q.key == k
                {
                    q.failed = false;
                    return false;
                }
                let id = TabId(k);
                if !self.has_live_page(id) {
                    return false;
                }
                self.pages.clear_recovery(id);
                self.visit_owed_is_due(id);
                // A sign-in page: is the site signed in in another Space? (`jars.rs`)
                self.ask_signed_in_elsewhere(id);
            }
            E::LoadFailed(k, u) => {
                if let Some(p) = &mut self.link_preview
                    && p.key == k
                {
                    p.loading = false;
                    p.failed = true;
                    return true;
                }
                if let Some(q) = &mut self.quick_preview
                    && q.key == k
                {
                    q.loading = false;
                    q.failed = true;
                    return true;
                }
                let id = TabId(k);
                if !self.has_live_page(id) || self.is_stale_load_failure(id, &u) {
                    return false;
                }
                self.hover_preview.on_tab_navigated(id);
                // Not a visit worth finding again: keep it out of history, and mark the tab.
                if self.site_info.as_ref().is_some_and(|i| i.tab == id) {
                    self.close_site_info();
                }
                if self.zoom_popover.as_ref().is_some_and(|p| p.tab == id) {
                    self.close_zoom_popover();
                }
                self.visit_failed(id, &u);
                let target_url = if !u.is_empty() {
                    u
                } else {
                    self.pages
                        .pending(id)
                        .map(str::to_string)
                        .or_else(|| self.b.tab(id).map(|t| t.url.clone()))
                        .unwrap_or_default()
                };
                if let Some(t) = self.b.tab_mut(id) {
                    t.loading = false;
                }
                let err_label = target_url.clone();
                let mut next = crate::recovery::RecoveryState::unavailable(target_url);
                if let Some(prev) = self.pages.recovery(id) {
                    next.details_open = prev.details_open;
                }
                self.pages.set_recovery(id, next);
                crate::ipc::on_load_failed(self, k, &err_label);
                self.dirty = true;
            }
            E::LoadFailedDetail { tab, url, code, error } => {
                let id = TabId(tab);
                if !self.has_live_page(id) || self.is_stale_load_failure(id, &url) {
                    return false;
                }
                crate::ipc::on_load_failed_detail(self, tab, &url, code, &error);
                if let Some(rec) = self.pages.recovery_mut(id) {
                    return rec.apply_load_detail(&url, code, &error);
                }
                return false;
            }
            E::OpenUrl(u) => {
                eprintln!("lointain: link from another app: {u}");
                match lointain_core::link_preview::route_external_url(&u) {
                    lointain_core::link_preview::ExternalUrlRoute::LightweightWindow => {
                        self.open_quick_preview(&u, tx);
                    }
                    lointain_core::link_preview::ExternalUrlRoute::NormalTab => {
                        // Non-web external opens (e.g. Finder "Open With" file:// PDFs) open as a
                        // normal tab in the main window, outside Private browsing.
                        if self.b.in_private()
                            && let Some(back) = self.b.private_return.or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id))
                        {
                            let _ = self.b.switch_space(back);
                        }
                        self.open_tab(&u);
                        self.engine.send(Command::Activate);
                    }
                }
            }
            E::LinkPreview { from, url, private } => {
                self.open_link_preview(Some(TabId(from)), &url, private, tx);
            }
            E::LinkPreviewEscape { key } => {
                if self.link_preview.as_ref().is_some_and(|p| p.key == key) {
                    return self.dismiss_link_preview(tx);
                }
                if self.quick_preview.as_ref().is_some_and(|q| q.key == key) {
                    return self.dismiss_quick_preview(tx);
                }
                return false;
            }
            E::LinkStatus { tab, url, pointer } => {
                return crate::link_status::on_status(self, TabId(tab), url, pointer);
            }
            E::LinkStatusDodge { tab, dodge } => {
                return crate::link_status::on_dodge(self, TabId(tab), dodge);
            }
            E::Closed(k) => {
                self.link_status.clear_tab(TabId(k));
                if self.link_preview.as_ref().is_some_and(|p| p.key == k) {
                    self.link_preview = None;
                    self.hide_preview_overlay();
                    if let Some(id) = self.b.current().active
                        && !self.is_native_tab(id)
                    {
                        self.engine.send(Command::FocusPage(id.0));
                    }
                    return true;
                }
                if self.quick_preview.as_ref().is_some_and(|q| q.key == k) {
                    self.quick_preview = None;
                    self.hide_quick_window();
                    return true;
                }
                // Only a tab that currently has a live page can close itself (`window.close()`,
                // or an extension closing its shadow tab). An app-initiated `CloseTab` detaches
                // the closing page in `crates/engine`, and any late or trace-replayed `Closed`
                // for a sleeping, kept-closed, or removed tab does nothing and costs no redraw.
                if !self.has_live_page(TabId(k)) {
                    return false;
                }
                // A page that closed itself (window.close() after a sign-in, say) closes its tab.
                // Not while the app quits: the page on screen closes with the browser window
                // then, and closing its tab would save a session without it.
                if !self.quitting && !rune::quitting() && self.b.tab(TabId(k)).is_some() {
                    self.close_for_good(TabId(k));
                }
            }
            E::Peek(sig) => {
                return crate::sidebar_peek::on_signal(self, sig, tx);
            }
            E::CookiesElsewhere { tab, req, jars } => {
                return self.on_cookies_elsewhere(tab, req, jars);
            }
            E::SessionCookies { req, origin, has_httponly } => {
                crate::ipc::on_session_cookies(self, req, &origin, has_httponly);
                return false;
            }
            E::BusyReason { tab, req, why } => {
                self.on_move_busy_reason(tab, req, why);
                return false;
            }
            E::Busy { tab, req, busy } => {
                // A move between Spaces asked (its own req range), else sleeping tabs did.
                if self.pending_move.as_ref().is_some_and(|p| p.req == req) {
                    return self.on_move_busy(tab, req, busy, tx);
                }
                return crate::sleep::on_busy(self, tab, req, busy, tx.clock());
            }
            E::Audio { tab, playing } => {
                return self.on_audio_event(tab, playing);
            }
            E::Zoom { tab, percent, can_in, can_out } => {
                return self.on_zoom_event(tab, percent, can_in, can_out);
            }
            E::ZoomMenu { tab } => {
                return self.on_zoom_menu(tab, tx);
            }
            E::ZoomDismiss => {
                return self.close_zoom_popover_with_tx(tx);
            }
            E::NavHistory { tab, req, current_index, entries } => {
                return self.on_nav_history_event(tab, req, current_index, entries);
            }
            E::NavHistoryDismiss => {
                return self.close_nav_history();
            }
            E::SwitcherStep { reverse } => {
                crate::switcher::step(self, reverse, tx);
            }
            E::SwitcherCommit => {
                crate::switcher::commit(self, tx);
            }
            E::SwitcherCancel => {
                crate::switcher::cancel(self, tx);
            }
            E::CommandHeld { held } => {
                return crate::tab_numbers::on_held(self, held, tx);
            }
            E::PageContextMenu(ctx) => {
                return self.open_page_menu(ctx, tx);
            }
            E::PageContextMenuDismiss { req } => {
                return self.on_page_menu_dismissed(req, tx);
            }
        }
        true
        })();
        self.surface_origin = prev_origin;
        dirty
    }

    /// True when a `LoadFailed` / `LoadFailedDetail` pair for `id` refers to an old superseded
    /// navigation or an idle tab's non-current address (shared URL normalization with `page_op`).
    fn is_stale_load_failure(&self, id: TabId, url: &str) -> bool {
        if url.is_empty() {
            return false;
        }
        let cur_url = self.b.tab(id).map(|t| t.url.as_str()).unwrap_or("");
        let loading = self.b.tab(id).is_some_and(|t| t.loading);
        let pend = self.pages.pending(id);
        let matches_cur = lointain_core::page_op::urls_match(cur_url, url);
        let matches_pend = pend.is_some_and(|p| lointain_core::page_op::urls_match(p, url));
        let matches_rec = self.pages.recovery(id).is_some_and(|r| {
            r.kind != crate::recovery::RecoveryKind::Crashed
                && !r.url.is_empty()
                && lointain_core::page_op::urls_match(&r.url, url)
        });
        let stale_idle = !loading && pend.is_none() && !matches_rec && !cur_url.is_empty() && !matches_cur;
        let stale_superseded = pend.is_some() && matches_cur && !matches_pend;
        stale_idle || stale_superseded
    }
}
