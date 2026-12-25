use super::*;

impl State {
    pub(crate) fn focus_tab_surface(&mut self, id: TabId) {
        self.engine.send(if self.is_native_tab(id) { Command::FocusUi } else { Command::FocusPage(id.0) });
    }
    // ---- Spaces let go --------------------------------------------------------------------

    /// Lets a normal space (current or background) go to the shelf, closing its running Chromium
    /// pages and offering immediate Undo.
    pub fn archive_space(&mut self, id: SpaceId) {
        if self.b.in_private() {
            return;
        }
        let Some(name) = self.b.space(id).filter(|s| !s.private).map(|s| s.name.clone()) else {
            return;
        };
        let was_active_space = self.b.active_space == id;
        let now = session::unix_now_secs();
        let pages: Vec<lointain_core::Tab> = self.b.space(id).into_iter().flat_map(|s| s.ordered()).filter_map(|t| self.b.tab(t).cloned()).collect();
        let Ok((archive_id, _, restore_index)) = self.b.archive_space(id, now) else {
            self.notify("The last space stays: make another one first");
            return;
        };
        for (slot, page) in pages.iter().enumerate() {
            let t = &page.id;
            self.toast.clear_source(lointain_core::toast::ToastSource::Tab(t.0));
            if self.created.contains(t) {
                self.hold_or_close(page, slot); // its key goes with the Space (`went_with`)
            }
            self.favicons.remove(t);
            self.favicon_origin.remove(t);
            self.nav.remove(t);
            self.forget_tab(*t);
        }
        self.held.went_with(archive_id);
        // Tabs closed in it before wait with it: ⇧⌘T never opens one in another Space.
        self.closed_wait_with_space(id, archive_id);
        self.space_dot_rects.remove(&id);
        if self.renaming.as_ref().is_some_and(|(sid, _)| *sid == id) {
            self.renaming = None;
        }
        if was_active_space {
            self.hover_preview.dismiss_hard();
            self.dismiss_tab_menu_quiet();
            self.close_appearance();
            self.close_site_info();
            self.folder_editor = None;
            self.focused_tab = None;
            self.focused_folder = None;
            self.hovered_folder = None;
            self.interrupt_drag(crate::drag::DragInterrupt::Cancel);
            if let Some(t) = self.b.current().active {
                if self.is_settings_tab(t) {
                    let hex = self.b.current().color.clone();
                    self.settings.sync_from(&self.config, hex.as_deref());
                    self.engine.send(Command::FocusUi);
                } else if self.is_history_tab(t) {
                    self.history_ui.filters_open = false;
                    self.open_menu.close();
                    self.history_ui.context = None;
                    self.queue_history_scroll_restore();
                    self.engine.send(Command::FocusUi);
                } else {
                    self.ensure_engine_tab(t);
                    self.focus_tab_surface(t);
                }
            } else {
                self.engine.send(Command::FocusUi);
            }
        }
        crate::spaces_footer::reveal_active(self);
        let note = format!("Let go of {name}");
        self.undo = Some(crate::drag::Undo {
            kind: crate::drag::UndoKind::ArchiveSpace { archive_id, restore_index, was_active_space },
            note: note.clone(),
            landed: None,
        });
        self.notify_undo(note);
        self.dirty = true;
    }

    /// Brings a space back from the shelf, switching to it with safe lazy loading
    /// (only its active web tab — and split partner when drawn — loads in Chromium) and offering
    /// immediate Undo.
    pub fn restore_archived_space(&mut self, id: ArchiveId) {
        if self.b.in_private() {
            return;
        }
        let Some(archive_index) = self.b.archived.iter().position(|a| a.id == id) else {
            return;
        };
        let name = self.b.archived[archive_index].name.clone();
        let archived_at = self.b.archived[archive_index].archived_at;
        let Ok(new_space_id) = self.b.restore_archived_space_at(id, None, true) else {
            return;
        };
        self.settle_runs();
        let ids: Vec<TabId> = self.b.space(new_space_id).map(|s| s.ordered().collect()).unwrap_or_default();
        self.bring_back_shelved(id, &ids);
        self.closed_back_with_space(id, new_space_id);
        let expected_space = self.b.space(new_space_id).expect("restored space exists").clone();
        let expected_tabs: Vec<lointain_core::Tab> = expected_space
            .ordered()
            .filter_map(|tid| self.b.tab(tid).cloned())
            .collect();

        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.close_appearance_picker();
        self.close_site_info();
        self.folder_editor = None;
        self.renaming = None;
        self.clear_new_space();
        self.focused_tab = None;
        self.focused_folder = None;
        self.hovered_folder = None;
        self.private_info_open = false;
        self.interrupt_drag(crate::drag::DragInterrupt::SwitchSpace);
        crate::spaces_footer::reveal_active(self);

        if let Some(t) = self.b.current().active {
            if self.is_settings_tab(t) {
                let hex = self.b.current().color.clone();
                self.settings.sync_from(&self.config, hex.as_deref());
                self.engine.send(Command::FocusUi);
            } else if self.is_history_tab(t) {
                self.history_ui.filters_open = false;
                self.open_menu.close();
                self.history_ui.context = None;
                self.queue_history_scroll_restore();
                self.engine.send(Command::FocusUi);
            } else {
                self.ensure_engine_tab(t);
                self.focus_tab_surface(t);
            }
        } else {
            self.engine.send(Command::FocusUi);
        }

        let note = format!("{name} restored");
        self.undo = Some(crate::drag::Undo {
            kind: crate::drag::UndoKind::RestoreArchivedSpace {
                space_id: new_space_id,
                archive_id: id,
                archive_index,
                archived_at,
                expected_space: Box::new(expected_space),
                expected_tabs,
            },
            note: note.clone(),
            landed: None,
        });
        self.notify_undo(note);
        self.dirty = true;
    }

    /// Permanently deletes a space from the shelf without touching browsing history, invalidating
    /// any stale Undo toast/state so it can never be resurrected.
    pub fn delete_archived_space(&mut self, id: ArchiveId) -> bool {
        if self.b.in_private() {
            return false;
        }
        let Some(gone) = self.forget_archived_space(id) else {
            return false;
        };
        self.undo = None;
        self.toast.clear_source(lointain_core::toast::ToastSource::MoveTab);
        self.notify_success(format!("Deleted {} for good", gone.name));
        true
    }

    /// A Space leaves the shelf for good, by hand or because its time is up. Its logins go with
    /// it: cookies now, the jar's folder at the next start. So do the tabs closed in it, and any
    /// page still waiting. A jar another Space still has is never touched.
    pub(crate) fn forget_archived_space(&mut self, id: ArchiveId) -> Option<lointain_core::ArchivedSpace> {
        let gone = self.b.delete_archived_space(id).ok()?;
        self.closed.retain(|c| c.with_space != Some(id));
        self.release_held_of(id);
        let shared = self.b.spaces.iter().any(|s| !s.private && s.jar == gone.jar) || self.b.archived.iter().any(|a| a.jar == gone.jar);
        if !shared {
            self.let_jar_go(gone.jar);
        }
        self.dirty = true;
        Some(gone)
    }

    // ---- tabs -------------------------------------------------------------------------------

    pub fn open_tab(&mut self, url: &str) {
        self.open_new_tab(url);
    }

    /// Opens `url` in a new tab of this space and gives it the keys; its id.
    pub fn open_new_tab(&mut self, url: &str) -> Option<TabId> {
        self.peek.hide_now();
        self.hover_preview.dismiss_hard();
        self.close_site_info();
        self.private_info_open = false;
        let space = self.b.active_space;
        // Every extension manager's address is Settings → Extensions, the only one.
        if let Some(target) = lointain_core::ext_manage::manager_page(url) {
            return self.open_manager_page(&target);
        }
        if let Some((section, id)) = url::settings_target(url) {
            if section == crate::settings::Section::Extensions.id() {
                self.ext_manager.shortcuts = false;
                return self.open_extensions_settings(id.as_deref());
            }
            if let Some(sec) = crate::settings::Section::ALL.into_iter().find(|s| s.id() == section) {
                self.open_settings_section(sec);
                return self.b.current().active.filter(|&id| self.is_settings_tab(id));
            }
        }
        if url::is_settings(url) {
            let existing = self.b.current().ordered().find(|&id| self.is_settings_tab(id));
            if let Some(existing) = existing {
                self.select(existing);
                return Some(existing);
            }
            let id = self.b.new_tab(space, url::SETTINGS_URL).ok()?;
            if let Some(t) = self.b.tab_mut(id) {
                t.title = "Settings".into();
                t.loading = false;
            }
            let hex = self.b.current().color.clone();
            self.settings.sync_from(&self.config, hex.as_deref());
            self.settings.feedback = None;
            self.settings.recording_key = None;
            self.settings.reset_armed = false;
            self.engine.send(Command::FocusUi);
            self.dirty = true;
            return Some(id);
        }
        if url::is_history(url) {
            let existing = self.b.current().ordered().find(|&id| self.is_history_tab(id));
            if let Some(existing) = existing {
                self.select(existing);
                return Some(existing);
            }
            let id = self.b.new_tab(space, url::HISTORY_URL).ok()?;
            if let Some(t) = self.b.tab_mut(id) {
                t.title = "History".into();
                t.loading = false;
            }
            self.history_ui.filters_open = false;
            self.open_menu.close();
            self.history_ui.context = None;
            self.queue_history_scroll_restore();
            self.engine.send(Command::FocusUi);
            self.dirty = true;
            return Some(id);
        }
        let clean = url::strip_pdf_navpanes(url);
        let id = self.b.new_tab(space, &clean).ok()?;
        self.settings.recording_key = None;
        self.settings.pending_conflict = None;
        self.settings.reset_armed = false;
        if !self.b.is_private(id) && crate::extensions::extension_id_of_url(&clean).is_none() {
            self.record_visit(id, &clean, "");
        }
        self.ensure_engine_tab(id);
        self.focus_tab_surface(id);
        self.dirty = true;
        Some(id)
    }

    pub fn navigate_active(&mut self, url: &str) {
        self.link_status.clear();
        self.close_site_info();
        self.close_nav_history();
        // An extension manager's address or a Settings section: Settings, on that section.
        if url::is_extensions(url) || url::settings_target(url).is_some() {
            self.open_new_tab(url);
            return;
        }
        if url::is_settings(url) {
            self.open_settings();
            return;
        }
        if url::is_history(url) {
            self.open_history();
            return;
        }
        let clean = url::strip_pdf_navpanes(url);
        let engine_url = url::with_pdf_navpanes_hidden(&clean);
        match self.b.current().active {
            Some(id) if self.b.tab(id).is_some_and(|t| t.url == "lointain://agent") => {
                self.open_new_tab(url);
            }
            Some(id) if self.is_native_tab(id) => {
                self.hover_preview.on_tab_navigated(id);
                if let Some(t) = self.b.tab_mut(id) {
                    t.url = clean.clone();
                    t.title = String::new();
                    t.loading = true;
                }
                if !self.b.is_private(id) {
                    self.record_visit(id, &clean, "");
                }
                self.ensure_engine_tab(id);
                self.focus_tab_surface(id);
                self.dirty = true;
            }
            Some(id) => {
                self.hover_preview.on_tab_navigated(id);
                self.leave_failed_load(id);
                self.ensure_engine_tab(id); // sweep: allow, defensive: the active tab has its page once Chromium is ready (Ready, select, open, close, switch, delete make it)
                self.engine.send(Command::Navigate { tab: id.0, url: engine_url });
                // The tab's address changes when Chromium reports the page took it (that is
                // also when it counts as a visit). A download link or a refused load leaves the
                // page and its address as they were; the pill shows the typed one meanwhile.
                self.pending.insert(id, clean);
                if let Some(t) = self.b.tab_mut(id) {
                    t.loading = true;
                }
                self.focus_tab_surface(id);
                self.dirty = true;
            }
            None => self.open_tab(&clean),
        }
    }

    pub fn select(&mut self, id: TabId) {
        crate::sidebar_keys::end(self);
        self.link_status.clear();
        self.tab_selection.clear();
        self.tab_selection.anchor = Some(id);
        self.close_link_preview_quiet();
        self.peek.hide_now();
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.renaming = None;
        self.clear_new_space();
        self.close_appearance();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
        if !self.is_settings_tab(id) {
            self.settings.recording_key = None;
            self.settings.reset_armed = false;
        }
        if self.b.select_tab(id).is_ok() {
            if self.is_settings_tab(id) {
                let hex = self.b.current().color.clone();
                self.settings.sync_from(&self.config, hex.as_deref());
                self.engine.send(Command::FocusUi);
            } else if self.is_history_tab(id) {
                self.history_ui.filters_open = false;
                self.open_menu.close();
                self.history_ui.context = None;
                self.queue_history_scroll_restore();
                self.engine.send(Command::FocusUi);
            } else {
                self.ensure_engine_tab(id);
                self.focus_tab_surface(id);
            }
            self.dirty = true;
        }
    }

    /// Closes `id`'s running page (`Cmd+W`, direct `×` / `−`):
    /// - Regular tabs are removed completely and remembered (`State::closed`) for `⇧⌘T`.
    /// - Pinned and kept tabs close their running CEF page, reset to original URL/title, and
    ///   remain in the sidebar as muted links (with Undo toast).
    ///
    /// A page holding typed text waits for Undo or ⇧⌘T to bring it back (`held.rs`).
    pub fn close(&mut self, id: TabId) {
        self.close_page_of(id, true);
    }

    /// [`State::close`] for a page that is gone already, or must not come back: Undo opens the
    /// tab's address again.
    pub(crate) fn close_for_good(&mut self, id: TabId) {
        self.close_page_of(id, false);
    }

    fn close_page_of(&mut self, id: TabId, hold: bool) {
        if self.link_preview.as_ref().is_some_and(|p| p.source_tab == Some(id)) {
            self.close_link_preview_quiet();
        }
        let was_private = self.b.is_private(id);
        let was_settings = self.is_settings_tab(id);
        let was_native = self.is_native_tab(id);
        let capture = crate::confirm::capture_single_close(self, id);
        let Some((before, kind)) = self.b.tab(id).cloned().zip(self.kind_of(id)) else { return };
        match self.b.close_page(id) {
            Ok(CloseOutcome::Removed) => {
                self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
                self.interrupt_drag(crate::drag::DragInterrupt::TabClosed(id));
                let page = self.close_or_hold(&before, hold && !was_native, !was_native);
                self.note_closed(&before, kind, false, page);
                if was_settings {
                    self.settings.recording_key = None;
                    self.settings.reset_armed = false;
                    self.settings.feedback = None;
                }
                self.created.remove(&id);
                self.favicons.remove(&id);
                self.favicon_origin.remove(&id);
                self.nav.remove(&id);
                self.forget_tab(id);
                self.prune_tab_selection();
                // The last private page closed (and no kept/pinned links left): end private session.
                if was_private && !was_native && self.b.private_space().and_then(|p| self.b.space(p)).is_some_and(|p| p.is_empty()) {
                    self.end_private();
                    return;
                }
                if let Some(cap) = capture {
                    let (undo, note) = crate::confirm::single_close_undo(cap, false);
                    self.undo = Some(undo);
                    self.notify_undo(note);
                }
                self.sync_focus_after_close(was_native);
                self.dirty = true;
            }
            Ok(CloseOutcome::KeptClosed) => {
                self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
                self.interrupt_drag(crate::drag::DragInterrupt::TabClosed(id));
                let had_page = !was_native && (self.created.contains(&id) || !self.engine_live);
                let page = self.close_or_hold(&before, hold && had_page, had_page);
                self.note_closed(&before, kind, true, page);
                self.created.remove(&id);
                self.nav.remove(&id);
                self.forget_tab(id);
                if let Some(cap) = capture {
                    let (undo, note) = crate::confirm::single_close_undo(cap, true);
                    self.undo = Some(undo);
                    self.notify_undo(note);
                }
                self.sync_focus_after_close(was_native);
                self.dirty = true;
            }
            Err(_) => {}
        }
    }

    /// Closes the page of `before`: held for its text with `hold`, else gone, when it `had_page`.
    fn close_or_hold(&mut self, before: &lointain_core::Tab, hold: bool, had_page: bool) -> Option<engine::TabKey> {
        if hold {
            return self.hold_or_close(before, 0);
        }
        if had_page {
            self.engine.send(Command::CloseTab(before.id.0));
        }
        None
    }

    /// Explicitly removes any tab (regular, kept, or pinned — open or closed) from its Space,
    /// closing its CEF page if open and offering Undo.
    pub fn remove_tab(&mut self, id: TabId) {
        self.take_off_sidebar(id, "Removed from Space".into());
    }

    /// [`State::remove_tab`] as L in the sidebar does it to a kept or pinned tab: the link leaves
    /// for the shelf. In private browsing, which has none, it closes.
    pub fn let_go_tab(&mut self, id: TabId) {
        let Some(name) = self.b.tab(id).map(|t| t.label()) else { return };
        let verb = if self.b.is_private(id) { "Closed" } else { "Let go of" };
        self.take_off_sidebar(id, format!("{verb} “{name}”"));
    }

    fn take_off_sidebar(&mut self, id: TabId, note: String) {
        let was_private = self.b.is_private(id);
        let was_native = self.is_native_tab(id);
        let Some((before, kind)) = self.b.tab(id).cloned().zip(self.kind_of(id)) else { return };
        let snap = self.snapshot_undo(note.clone(), Some(id));
        if self.b.close_tab(id).is_ok() {
            self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
            self.interrupt_drag(crate::drag::DragInterrupt::TabClosed(id));
            let had_page = !was_native && (self.created.contains(&id) || (before.open && !self.engine_live));
            let page = self.close_or_hold(&before, had_page, had_page);
            self.note_closed(&before, kind, false, page);
            self.favicons.remove(&id);
            self.favicon_origin.remove(&id);
            self.nav.remove(&id);
            self.forget_tab(id);
            self.prune_tab_selection();
            if was_private && !was_native && self.b.private_space().and_then(|p| self.b.space(p)).is_some_and(|p| p.is_empty()) {
                self.end_private();
                return;
            }
            self.undo = Some(snap);
            self.notify_undo(note);
            self.sync_focus_after_close(was_native);
            self.dirty = true;
        }
    }

    pub(crate) fn sync_focus_after_close(&mut self, was_native: bool) {
        if let Some(next) = self.b.current().active {
            if self.is_native_tab(next) {
                if self.is_history_tab(next) {
                    self.queue_history_scroll_restore();
                }
                self.engine.send(Command::FocusUi);
            } else {
                self.ensure_engine_tab(next);
                if was_native {
                    self.focus_tab_surface(next);
                }
            }
        }
    }

    // ---- private browsing ------------------------------------------------------------------

    /// Goes to the private session (⇧⌘N), opening one when none is open: a space whose pages
    /// have their own cookie jar and leave nothing behind.
    /// ⇧⌘N again, from inside, goes back to the space it was opened from (the session stays).
    pub fn open_private(&mut self) {
        self.link_status.clear();
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.renaming = None;
        self.clear_new_space();
        self.focused_tab = None;
        self.focused_folder = None;
        self.hovered_folder = None;
        self.folder_editor = None;
        self.renaming = None;
        self.clear_new_space();
        self.drag_folder_hover = None;
        self.tab_selection.reset_all();
        self.undo = None;
        self.dismiss_confirm_quiet();
        self.close_appearance_picker();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
        self.settings.recording_key = None;
        self.settings.pending_conflict = None;
        self.settings.reset_armed = false;
        if self.b.in_private() && self.b.current().is_empty() {
            // Nothing opened: stepping out ends it, with nothing to say, while preserving any unread
            // normal-space error that `end_private` tucked into `held`.
            self.end_private();
            self.toast.dismiss_for(false);
            self.toast_last_clock = None;
            return;
        }
        if self.b.in_private() {
            let back = self.b.private_return.or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id));
            if let Some(back) = back {
                self.switch_space(back);
            }
            return;
        }
        // The empty private space says what it is on its own: no notice over it.
        crate::suggest::clear(self);
        self.b.open_private("Private");
        crate::spaces_footer::reveal_active(self);
        if let Some(t) = self.b.current().active {
            self.ensure_engine_tab(t); // sweep: allow, defensive: a private tab gets its page when it opens (open_tab, OpenTab)
            self.focus_tab_surface(t);
        } else {
            self.engine.send(Command::FocusUi);
        }
        self.dirty = true;
    }

    /// Goes into the private session (made when none is open) with no focus handed over: the
    /// caller opens or shows a page next.
    pub(super) fn enter_private(&mut self) {
        self.close_appearance_picker();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
        let (_, new) = self.b.open_private("Private");
        crate::spaces_footer::reveal_active(self);
        if new {
            self.notify("Private browsing: Lointain keeps nothing you do here");
        }
    }

    /// ⇧⌘↵ in the bar: the choice opens as a private page (an address, a search, an open
    /// tab's page or a history entry), whatever space you are in.
    pub fn choose_private(&mut self, item: Option<Item>, tx: &mut Tx) {
        let url = match item.as_ref().map(|i| &i.target) {
            Some(Target::Open(u) | Target::Search(u)) => Some(u.clone()),
            Some(Target::Tab(id)) => self.b.tab(*id).map(|t| t.url.clone()),
            _ => None,
        };
        let Some(url) = url else {
            // Commands, spaces and mods have no page to open privately: run them as Enter does.
            return self.choose(item, false, tx);
        };
        self.close_bar(tx);
        if !self.b.in_private() {
            self.enter_private();
        }
        self.open_tab(&url);
    }

    /// Ends the private session: closes its pages, lets Chromium drop its cookie jar, forgets
    /// its closed tabs, and goes back to the space it was opened from.
    pub fn end_private(&mut self) {
        self.link_status.clear();
        self.nav_history.clear_private_icons();
        self.close_nav_history();
        if self.link_preview.as_ref().is_some_and(|p| p.private) {
            self.close_link_preview_quiet();
        }
        self.peek.hide_now();
        self.dismiss_tab_menu_quiet();
        self.focused_tab = None;
        self.focused_folder = None;
        self.hovered_folder = None;
        self.folder_editor = None;
        self.renaming = None;
        self.clear_new_space();
        self.drag_folder_hover = None;
        self.tab_selection.reset_all();
        self.undo = None;
        self.dismiss_confirm_quiet();
        self.close_appearance_picker();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
        self.settings.recording_key = None;
        self.settings.pending_conflict = None;
        self.settings.reset_armed = false;
        let Some(pid) = self.b.private_space() else { return };
        let Ok(closed) = self.b.end_private() else { return };
        crate::spaces_footer::reveal_active(self);
        self.hover_preview.on_private_ended(&closed);
        self.audio.on_private_ended(&closed);
        self.interrupt_drag(crate::drag::DragInterrupt::Cancel);
        for t in &closed {
            if self.created.remove(t) {
                self.engine.send(Command::CloseTab(t.0));
            }
            self.favicons.remove(t);
            self.favicon_origin.remove(t);
            self.nav.remove(t);
            self.forget_tab(*t);
        }
        // Nothing of the session waits to come back either.
        self.release_held_private();
        self.engine.send(Command::EndPrivate);
        self.closed.retain(|c| c.tab.space != pid);
        // Words typed into find on a private page are not kept for the next ⌘F.
        self.find = Default::default();
        // The bar may show a private address (⌘L on a private page): it closes, emptied.
        crate::suggest::clear(self);
        self.bar.scope = None;
        self.bar.saved_query.clear();
        self.bar.saved_sel = 0;
        self.bar.pop_swallow_repeat = false;
        if self.bar.open {
            self.bar.open = false;
            self.bar.card_rect = None;
            crate::bar::sync_card_rect(self);
            crate::sync_bar_overlay_no_tx(self);
        }
        self.bar.query = TextEdit::new("");

        if let Some(t) = self.b.current().active {
            self.ensure_engine_tab(t); // sweep: allow, defensive: the space ended into was shown before, so its active page exists
            self.focus_tab_surface(t);
        } else {
            self.engine.send(Command::FocusUi);
        }
        let n = std::mem::take(&mut self.private_pages).max(closed.len());
        self.end_armed = None;
        // Private leaves nothing behind: drop any private downloads and private toasts (including
        // held private errors) before posting the non-private confirmation.
        self.downloads.retain(|i| !i.private);
        self.download_confirmed.retain(|id, _| self.downloads.iter().any(|i| i.id == *id));
        self.download_pending.retain(|id, _| self.downloads.iter().any(|i| i.id == *id));
        self.downloads_drawer.reset_transient();
        self.toast.clear_private();
        let ended = lointain_core::toast::Toast::success(match n {
            0 => "Private browsing ended".to_string(),
            1 => "Private browsing ended · 1 page closed".to_string(),
            _ => format!("Private browsing ended · {n} pages closed"),
        })
        .with_private(false);
        self.push_toast(ended);
        self.dirty = true;
    }

    /// Creates the Chromium window for a tab the first time it is shown: restored sessions
    /// load lazily, like a browser that saves memory. Native internal tabs (`lointain://settings`,
    /// `lointain://history`) never create a Chromium window.
    pub fn ensure_engine_tab(&mut self, id: TabId) {
        // A page whose tab now belongs to a space with another cookie jar (a move that did not
        // reopen it, such as a whole folder's) is let go here and made again in its own jar:
        // a page shown is always in its space's jar.
        if self.created.contains(&id) && self.page_jars.get(&id).is_some_and(|jar| *jar != self.b.tab_jar(id)) {
            self.page_jars.remove(&id);
            crate::sleep::let_page_go(self, id);
        }
        if !self.engine_live || self.created.contains(&id) || self.is_native_tab(id) {
            return;
        }
        if let Some(t) = self.b.tab(id) {
            let url = url::with_pdf_navpanes_hidden(&t.url);
            if self.b.is_private(id) && !self.held.reopening() {
                self.private_pages += 1;
            }
            // In the private session's jar, or its space's own.
            self.create_page(id, url);
            // A sleeping tab wakes here; a page made out of view starts counting toward sleep.
            self.sleep.woke(id);
            // Re-apply per-tab or site mute immediately on tab creation/wake (sends nothing for unmuted tabs).
            self.sync_tab_audio_mute(id);
        }
    }

    /// Tabs in the current space in the sidebar's order, a closed folder's too: what next and
    /// previous tab walk. An open
    /// extension page is a row like any other tab (its dock button shows it too), so the numbers
    /// never shift when the dock scrolls.
    pub fn visible_ordered(&self) -> Vec<TabId> {
        self.b.current().ordered().collect()
    }

    /// Next and previous tab: a split pair is one stop, as for ⌘1–9, and a closed folder's tabs
    /// are stops too, so the keys can reach them.
    pub fn cycle_tab(&mut self, dir: isize) {
        let order = self.slots_of(self.visible_ordered());
        if order.is_empty() {
            return;
        }
        let sp = self.b.current();
        let here = |a: TabId| order.iter().position(|t| *t == a || sp.split_of(a).is_some_and(|x| x.has(*t)));
        let i = sp.active.and_then(here).unwrap_or(0) as isize;
        let next = order[(i + dir).rem_euclid(order.len() as isize) as usize];
        self.select(next);
    }

    /// What ⌘1–9 count: the tabs the sidebar shows a row for, so none in a closed folder, nor in
    /// one an agent's own tab stands for.
    pub fn numbered_slots(&self) -> Vec<TabId> {
        self.slots_of(self.visible_ordered().into_iter().filter(|id| self.has_row(*id)).collect())
    }

    fn has_row(&self, id: TabId) -> bool {
        self.b.current().folder_of(id).is_none_or(|f| f.open && !self.tasks.chats.contains_key(&f.id))
    }

    /// `order` with a split pair (one row, or one pin tile) as one stop: the side of the pair used
    /// last, the one it would show focused.
    fn slots_of(&self, order: Vec<TabId>) -> Vec<TabId> {
        let sp = self.b.current();
        let used = |id: TabId| self.b.tab(id).map_or(0, |t| t.last_active);
        let mut slots = Vec::with_capacity(order.len());
        for (i, &id) in order.iter().enumerate() {
            match sp.split_of(id).and_then(|x| x.partner(id)) {
                Some(o) if order[..i].contains(&o) => {}
                Some(o) if order.contains(&o) => slots.push(if used(o) > used(id) { o } else { id }),
                _ => slots.push(id),
            }
        }
        slots
    }

    /// Where ⌘`n` goes, of `slots` ([`Self::numbered_slots`]). The number of the split pair you
    /// are already in goes to its other side, so the same key walks between the two pages.
    pub fn numbered_tab(&self, slots: &[TabId], n: u8) -> Option<TabId> {
        let id = *if n == 9 { slots.last() } else { slots.get(n as usize - 1) }?;
        let sp = self.b.current();
        let other = sp.active.filter(|a| *a == id).and_then(|a| sp.split_of(a).and_then(|x| x.partner(a))).filter(|o| self.has_row(*o));
        Some(other.unwrap_or(id))
    }

    /// ⌘1–9.
    pub fn nth_tab(&mut self, n: u8) {
        if let Some(id) = self.numbered_tab(&self.numbered_slots(), n) {
            self.select(id);
        }
    }

    pub fn switch_space(&mut self, id: SpaceId) {
        self.link_status.clear();
        self.close_link_preview_quiet();
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.renaming = None;
        self.clear_new_space();
        self.focused_tab = None;
        self.focused_folder = None;
        self.hovered_folder = None;
        self.folder_editor = None;
        self.renaming = None;
        self.clear_new_space();
        self.drag_folder_hover = None;
        self.tab_selection.reset_all();
        if self.b.in_private() || self.b.space(id).is_some_and(|s| s.private) {
            self.undo = None;
        }
        self.close_appearance_picker();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.copy_hint.on_private_ended();
        self.private_info_open = false;
        self.settings.recording_key = None;
        self.settings.pending_conflict = None;
        self.settings.reset_armed = false;
        if self.b.switch_space(id).is_ok() {
            crate::spaces_footer::reveal_active(self);
            self.interrupt_drag(crate::drag::DragInterrupt::SwitchSpace);
            self.landed = None;
            // The keys go with the space: to its page, or to the browser when it has none
            // (they stayed with the last space's page, so typing went nowhere you could see).
            if let Some(t) = self.b.current().active {
                if self.is_settings_tab(t) {
                    let hex = self.b.current().color.clone();
                    self.settings.sync_from(&self.config, hex.as_deref());
                    self.engine.send(Command::FocusUi);
                } else if self.is_history_tab(t) {
                    self.history_ui.filters_open = false;
                    self.open_menu.close();
                    self.history_ui.context = None;
                    self.queue_history_scroll_restore();
                    self.engine.send(Command::FocusUi);
                } else {
                    self.ensure_engine_tab(t);
                    self.focus_tab_surface(t);
                }
            } else {
                self.engine.send(Command::FocusUi);
            }
            self.dirty = true;
        }
    }

    pub fn cycle_space(&mut self, dir: isize) {
        self.b.cycle_space(dir);
        let id = self.b.active_space;
        self.switch_space(id);
    }
}
