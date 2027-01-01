use super::*;

/// What left the sidebar when a folder's tabs went.
#[derive(Clone, Copy)]
enum Went {
    /// The tabs, each on its own: ⇧⌘T brings them back.
    Tabs,
    /// Their pages alone: the links stay.
    Pages,
    /// The whole folder, to the shelf.
    Folder,
}

impl State {
    // ---- markers: kept links & folders ------------------------------------------------------

    /// Explicitly keeps `id` as a preserved link in its space (with Undo toast).
    pub fn keep_tab(&mut self, id: TabId) {
        let Some(sp_id) = self.b.tab(id).map(|t| t.space) else { return };
        let sp_name = self.b.space(sp_id).map(|s| s.name.clone()).unwrap_or_default();
        let note = format!("Kept in {sp_name}");
        let snap = self.snapshot_undo(note.clone(), Some(id));
        if self.b.keep_tab(id).is_ok() {
            self.undo = Some(snap);
            self.notify_undo(note);
            self.landed = Some(id);
            self.dirty = true;
        }
    }

    /// Keep, pressed: a kept tab moves back to regular tabs, any other (a pinned one too, whose
    /// tile it leaves) is kept.
    pub fn toggle_keep(&mut self, id: TabId) {
        match self.kind_of(id) {
            Some(lointain_core::TabKind::Kept) => self.release_tab(id),
            _ => self.keep_tab(id),
        }
    }

    /// Keep, pressed on a folder: kept becomes regular, regular kept.
    pub fn toggle_keep_folder(&mut self, fid: FolderId) {
        let kept = self.b.folder_space(fid).and_then(|sp| self.b.space(sp)).and_then(|s| s.folder(fid)).is_some_and(|f| f.section == Section::Kept);
        self.convert_folder(fid, if kept { Section::Regular } else { Section::Kept });
    }

    /// Releases a pinned or kept tab back to regular tabs (opening it if closed, with Undo toast).
    pub fn release_tab(&mut self, id: TabId) {
        let snap = self.snapshot_undo("No longer kept", Some(id));
        if self.b.release_tab(id).is_ok() {
            self.undo = Some(snap);
            self.notify_undo("No longer kept");
            self.landed = Some(id);
            self.dirty = true;
        }
    }

    /// Returns a navigated-away kept or pinned tab back to its saved original URL.
    pub fn return_to_original(&mut self, id: TabId) {
        let Ok(orig) = self.b.return_to_original(id) else { return };
        self.hover_preview.on_tab_navigated(id);
        self.leave_failed_load(id);
        self.dismiss_for_teardown(crate::surfaces::Teardown::TabNavigate);
        if self.pages.is_live(id) {
            let engine_url = url::with_pdf_navpanes_hidden(&orig);
            self.engine.send(Command::Navigate { tab: id.0, url: engine_url });
            if let Some(t) = self.b.tab_mut(id) {
                t.loading = true;
            }
        }
        self.dirty = true;
    }

    /// Updates a navigated-away kept or pinned tab's saved URL/title to its current page (with Undo).
    pub fn update_saved_url(&mut self, id: TabId) {
        let snap = self.snapshot_undo("Saved URL updated", None);
        if self.b.update_saved_url(id).is_ok() {
            self.undo = Some(snap);
            self.notify_undo("Saved URL updated");
            self.dirty = true;
        }
    }

    /// Moves `id` into folder `fid` (inheriting the folder's kept/regular section, with Undo).
    pub fn place_tab_in_folder(&mut self, id: TabId, fid: FolderId) {
        let cur_id = self.b.active_space;
        let Some(end) = self.b.current().folder(fid).map(|f| f.tabs.len()) else { return };
        let in_same = self.b.current().folder(fid).is_some_and(|f| f.tabs.contains(&id));
        if in_same {
            return;
        }
        let snap = self.snapshot_undo("Moved to folder", Some(id));
        if self.b.place_tab_at(id, cur_id, Placement::Folder(fid), end).is_ok() {
            self.undo = Some(snap);
            self.notify_undo("Moved to folder");
            self.landed = Some(id);
            self.dirty = true;
        }
    }

    /// Opens the inline folder create or rename editor in the sidebar and focuses its text input.
    /// Re-triggering the exact same open editor keeps its draft intact; opening a different folder
    /// editor commits any non-empty open draft first so nothing is lost silently.
    pub fn start_folder_editor(&mut self, folder: Option<FolderId>, section: Section, initial_tabs: Vec<TabId>, tx: &mut Tx) {
        if !self.prepare_open(crate::surfaces::Surface::FolderEditor, tx) {
            return;
        }
        if let Some(cur) = &self.folder_editor {
            if cur.space == self.b.active_space
                && cur.folder == folder
                && cur.section == section
                && cur.initial_tabs == initial_tabs
            {
                tx.focus_when_shown("folder-editor-input", false);
                self.folder_editor_took_keys();
                tx.animated();
                return;
            }
            self.commit_folder_editor_quiet(false, false, false);
        }
        if !self.sidebar && !self.peek.is_visible() {
            self.sidebar = true;
            self.sidebar_anim = None;
        }
        let initial_text = folder
            .and_then(|fid| self.b.current().folder(fid))
            .map(|f| f.name.clone())
            .unwrap_or_default();
        let mut input = TextEdit::new(&initial_text);
        input.set_selection(0, initial_text.len());
        input.focused = true;
        self.folder_editor = Some(FolderEditor {
            space: self.b.active_space,
            folder,
            section,
            initial_tabs,
            input,
            error: None,
            holds_keys: true,
        });
        tx.focus_when_shown("folder-editor-input", false);
        tx.animated();
    }

    /// The folder field got the keys (asked for, or typed in).
    pub(crate) fn folder_editor_took_keys(&mut self) {
        if let Some(ed) = &mut self.folder_editor {
            ed.holds_keys = true;
        }
    }

    /// A page has the keys now, so a kept draft no longer asks for them back.
    pub(crate) fn folder_editor_lost_keys(&mut self) {
        if let Some(ed) = &mut self.folder_editor {
            ed.holds_keys = false;
        }
    }

    /// Commits the inline sidebar folder editor. Returns `true` on success, `false` on validation error.
    pub fn commit_folder_editor(&mut self, tx: &mut Tx) -> bool {
        let Some(ed) = self.folder_editor.clone() else { return false };
        let name = ed.input.text.trim();
        if name.is_empty() {
            if let Some(cur) = &mut self.folder_editor {
                cur.error = Some("Enter a folder name.".into());
                cur.holds_keys = true;
            }
            tx.focus("folder-editor-input", false);
            return false;
        }
        match self.apply_folder_editor(&ed, true, false) {
            Ok(Some(fid)) => {
                self.folder_editor = None;
                tx.scroll_into_view(format!("folder-{}", fid.0));
                tx.animated();
                true
            }
            Ok(None) => {
                self.folder_editor = None;
                tx.animated();
                true
            }
            Err(lointain_core::Refused::DuplicateFolderName) => {
                if let Some(cur) = &mut self.folder_editor {
                    cur.error = Some("Choose a different folder name.".into());
                    cur.holds_keys = true;
                }
                tx.focus("folder-editor-input", false);
                tx.animated();
                false
            }
            Err(_) => {
                self.folder_editor = None;
                tx.animated();
                false
            }
        }
    }

    /// Quietly commits a valid non-empty folder edit before replacing the editor with another
    /// surface (sharing [`Self::apply_folder_editor`] so bulk-create Undo and unsplit stay exact).
    /// Empty drafts cancel silently.
    /// - When `keep_selection` is true (e.g. opening `TabMenu` on a multi-tab selection), preserves
    ///   `tab_selection` so the menu still targets the selected tabs.
    /// - When `keep_on_duplicate` is true (same-Space transitions that do not take the sidebar text
    ///   field, such as `Bar` or `TabSwitch`), keeps the editor and its typed draft + inline error
    ///   open on `DuplicateFolderName` so neither the typed name nor selected tabs are lost.
    /// - Otherwise (`SpaceSwitch` or competing sidebar editor/popover), closes the editor and posts
    ///   `"Name not changed — “{name}” already exists"` (rename) or `"Folder not saved — “{name}”
    ///   already exists"` (new folder).
    /// - When `space_changed_note` is true (crossing `Boundary::SpaceSwitch`), says
    ///   `"Folder saved in <Space>"` so the notice names which Space received the folder.
    pub(crate) fn commit_folder_editor_quiet(&mut self, keep_selection: bool, keep_on_duplicate: bool, space_changed_note: bool) {
        let Some(mut ed) = self.folder_editor.take() else { return };
        let name = ed.input.text.trim();
        if name.is_empty() {
            return;
        }
        if let Err(lointain_core::Refused::DuplicateFolderName) = self.apply_folder_editor(&ed, !keep_selection, space_changed_note) {
            if keep_on_duplicate {
                ed.error = Some("Choose a different folder name.".into());
                self.folder_editor = Some(ed);
            } else if ed.folder.is_some() {
                self.notify(format!("Name not changed — “{name}” already exists"));
            } else {
                self.notify(format!("Folder not saved — “{name}” already exists"));
            }
        }
    }

    /// Shared core for [`Self::commit_folder_editor`] and [`Self::commit_folder_editor_quiet`].
    /// Always saves into `ed.space` (never a newly switched Space).
    /// Returns `Ok(Some(fid))` when created/renamed, `Ok(None)` when renaming to the same name.
    fn apply_folder_editor(
        &mut self,
        ed: &FolderEditor,
        clear_selection: bool,
        space_changed_note: bool,
    ) -> Result<Option<FolderId>, lointain_core::Refused> {
        let name = ed.input.text.trim();
        let sp = ed.space;
        let Some(cur) = self.b.space(sp) else {
            return Err(lointain_core::Refused::NoSuchSpace);
        };
        if let Some(fid) = ed.folder
            && cur.folder(fid).is_some_and(|f| f.name == name)
        {
            return Ok(None);
        }
        let is_private = cur.private;
        let space_name = cur.name.clone();
        let origins: Vec<crate::drag::MovedTabOrigin> = if ed.folder.is_none() && !ed.initial_tabs.is_empty() {
            ed.initial_tabs
                .iter()
                .filter_map(|&tid| {
                    let (placement, index) = cur.placement_of(tid)?;
                    let fallback_section = if cur.is_preserved(tid) { Section::Kept } else { Section::Regular };
                    Some(crate::drag::MovedTabOrigin { tab: tid, placement, index, fallback_section })
                })
                .collect()
        } else {
            Vec::new()
        };
        let initial_set: HashSet<TabId> = ed.initial_tabs.iter().copied().collect();
        let splits: Vec<lointain_core::Split> = if ed.folder.is_none() && !ed.initial_tabs.is_empty() {
            cur.splits
                .iter()
                .copied()
                .filter(|s| initial_set.contains(&s.a) || initial_set.contains(&s.b))
                .collect()
        } else {
            Vec::new()
        };
        let note = if space_changed_note { format!("Folder saved in {space_name}") } else { "Folder saved".to_string() };
        let snap = self.snapshot_undo(&note, None);
        let fid = match ed.folder {
            Some(fid) => self.b.rename_folder(sp, fid, name).map(|_| fid)?,
            None => {
                let fid = self.b.create_folder(sp, name, ed.section, &ed.initial_tabs)?;
                for &tid in &ed.initial_tabs {
                    let _ = self.b.unsplit(tid);
                }
                fid
            }
        };
        if clear_selection {
            self.clear_tab_selection();
        } else {
            self.prune_tab_selection();
        }
        if ed.folder.is_none() && !origins.is_empty() {
            self.undo = Some(crate::drag::Undo {
                kind: crate::drag::UndoKind::BulkCreateFolder {
                    space: sp,
                    folder: fid,
                    private: is_private,
                    origins,
                    splits,
                },
                note: note.clone(),
                landed: None,
            });
        } else {
            self.undo = Some(snap);
        }
        self.notify_undo(note);
        self.dirty = true;
        Ok(Some(fid))
    }

    pub fn cancel_folder_editor(&mut self) {
        self.folder_editor = None;
    }

    /// Starts inline Space rename in the sidebar header for the current normal Space, preselecting
    /// its existing name and focusing the input.
    pub fn start_space_rename(&mut self, sid: SpaceId, tx: &mut Tx) {
        if self.b.in_private() || sid != self.b.active_space || !self.b.space(sid).is_some_and(|s| !s.private) {
            return;
        }
        if !self.prepare_open(crate::surfaces::Surface::Renaming, tx) {
            return;
        }
        if self.renaming.as_ref().is_some_and(|(id, _)| *id == sid) {
            tx.focus_when_shown("space-rename-input", false);
            tx.animated();
            return;
        }
        let Some(sp) = self.b.space(sid).filter(|s| !s.private && sid == self.b.active_space) else {
            return;
        };
        let current_name = sp.name.clone();
        if !self.sidebar && !self.peek.is_visible() {
            self.sidebar = true;
            self.sidebar_anim = None;
        }
        let mut edit = TextEdit::new(&current_name);
        edit.set_selection(0, current_name.len());
        edit.focused = true;
        self.renaming = Some((sid, edit));
        self.renaming_focused = false;
        self.engine.send(Command::FocusUi);
        tx.focus_when_shown("space-rename-input", false);
        tx.animated();
    }

    /// Renames a normal Space by id with targeted Undo (preserving identity, order, active page,
    /// colours, tabs, folders, and unrelated edits). Returns `true` when valid (including no-op
    /// when unchanged), `false` if refused (empty, missing, or private).
    pub fn rename_space_to(&mut self, sid: SpaceId, raw_name: &str) -> bool {
        if self.b.in_private() {
            return false;
        }
        let Some(prev_name) = self.b.space(sid).filter(|s| !s.private).map(|s| s.name.clone()) else {
            return false;
        };
        let Ok(clean) = lointain_core::Browser::normalize_space_name(raw_name) else {
            return false;
        };
        if clean == prev_name {
            return true;
        }
        if self.b.rename_space(sid, &clean).is_err() {
            return false;
        }
        self.undo = Some(crate::drag::Undo {
            kind: crate::drag::UndoKind::RenameSpace {
                space: sid,
                prev_name,
                expected_name: clean,
            },
            note: "Space renamed".into(),
            landed: None,
        });
        self.notify_undo("Space renamed");
        self.dirty = true;
        true
    }

    /// Commits an active inline Space rename (Enter or compact check button). Refuses empty names
    /// while keeping edit mode open so the user can type a valid name or press Escape.
    pub fn commit_space_rename(&mut self, tx: &mut Tx) -> bool {
        let Some((sid, edit)) = self.renaming.as_ref() else { return false };
        let sid = *sid;
        if self.b.in_private() || self.b.active_space != sid || !self.b.space(sid).is_some_and(|s| !s.private) {
            self.renaming = None;
            tx.animated();
            return false;
        }
        if edit.text.trim().is_empty() {
            tx.focus("space-rename-input", false);
            tx.animated();
            return false;
        }
        let raw = edit.text.clone();
        self.renaming = None;
        self.renaming_focused = false;
        let ok = self.rename_space_to(sid, &raw);
        tx.focus("space-name", false);
        tx.animated();
        ok
    }

    /// Shared quiet commit-or-cancel core for [`Self::commit_space_rename_from_blur`] and
    /// [`crate::surfaces`] inline-editor replacement.
    pub(crate) fn commit_space_rename_quiet(&mut self) {
        self.renaming_focused = false;
        let Some((sid, edit)) = self.renaming.take() else { return };
        if !self.b.in_private()
            && self.b.active_space == sid
            && self.b.space(sid).is_some_and(|s| !s.private)
            && !edit.text.trim().is_empty()
        {
            self.rename_space_to(sid, &edit.text);
        }
    }

    /// Commits an active inline Space rename on outside click / focus loss when the trimmed name is
    /// valid, or cleanly cancels edit mode without changing the Space name if empty or stale.
    pub fn commit_space_rename_from_blur(&mut self, tx: &mut Tx) {
        if self.renaming.is_none() {
            self.renaming_focused = false;
            return;
        }
        self.commit_space_rename_quiet();
        tx.animated();
    }

    /// Cancels an active inline Space rename without modifying the Space name.
    pub fn cancel_space_rename(&mut self, tx: &mut Tx) {
        self.renaming_focused = false;
        if self.renaming.take().is_some() {
            self.restore_focus_on_close(
                crate::surfaces::FocusClose::new(crate::surfaces::Surface::Renaming)
                    .explicit_ui("space-name", false),
                tx,
            );
            tx.animated();
        }
    }

    /// Quietly clears any active inline New Space editor without creating a Space.
    pub(crate) fn clear_new_space(&mut self) -> bool {
        self.creating_space_empty_tried = false;
        self.creating_space.take().is_some()
    }

    /// Starts inline New Space creation in the sidebar header (opened by footer `+`).
    /// Creates no Space until committed so Escape or blur leaves zero phantom Spaces.
    pub fn start_new_space(&mut self, tx: &mut Tx) {
        if !self.prepare_open(crate::surfaces::Surface::CreatingSpace, tx) {
            return;
        }
        if !self.sidebar && !self.peek.is_visible() {
            self.sidebar = true;
            self.sidebar_anim = None;
        }
        let mut edit = TextEdit::new("");
        edit.focused = true;
        self.creating_space = Some(edit);
        self.creating_space_empty_tried = false;
        self.engine.send(Command::FocusUi);
        tx.focus_when_shown("space-create-input", false);
        tx.animated();
    }

    /// Commits an active inline New Space creation (Enter or compact check button) using the
    /// next automatic palette colour. Refuses empty names while keeping the editor open so no
    /// phantom Space is ever created.
    pub fn commit_new_space(&mut self, tx: &mut Tx) -> bool {
        let Some(edit) = self.creating_space.as_ref() else { return false };
        let Ok(clean) = lointain_core::Browser::normalize_space_name(&edit.text) else {
            self.creating_space_empty_tried = true;
            tx.focus("space-create-input", false);
            tx.animated();
            return false;
        };
        self.clear_new_space();
        self.dismiss_for_boundary(crate::surfaces::Boundary::SpaceSwitch);
        self.tab_selection.reset_all();
        self.end_armed = None;
        self.b.new_space(&clean);
        crate::spaces_footer::reveal_active(self);
        self.dirty = true;
        tx.focus("space-name", false);
        tx.animated();
        true
    }

    /// Cancels an active inline New Space creation without creating any Space.
    pub fn cancel_new_space(&mut self, tx: &mut Tx) {
        if self.clear_new_space() {
            self.restore_focus_on_close(
                crate::surfaces::FocusClose::new(crate::surfaces::Surface::CreatingSpace)
                    .explicit_ui("new-space-button", false),
                tx,
            );
            tx.animated();
        }
    }

    pub fn toggle_folder(&mut self, fid: FolderId) {
        let sp = self.b.active_space;
        if self.b.toggle_folder(sp, fid).is_ok() {
            self.prune_tab_selection();
            self.dirty = true;
        }
    }

    /// Double-clicking a folder header starts inline rename. Because Rune runs `on_press` on both
    /// clicks of a double-click, the two toggles (`open -> !open -> open`) have already restored
    /// the folder's original open/collapsed state.
    pub fn double_click_rename_folder(&mut self, fid: FolderId, tx: &mut Tx) {
        let section = self.b.current().folder(fid).map(|f| f.section).unwrap_or(Section::Kept);
        self.start_folder_editor(Some(fid), section, vec![], tx);
    }

    pub fn convert_folder(&mut self, fid: FolderId, target: Section) {
        self.end_run(fid);
        let Some(sp) = self.b.folder_space(fid) else { return };
        let name = self.b.space(sp).and_then(|x| x.folder(fid)).map(|f| f.name.clone()).unwrap_or_default();
        let note = if target == Section::Kept { format!("Kept “{name}”") } else { format!("“{name}” is no longer kept") };
        let snap = self.snapshot_undo(note.clone(), None);
        if self.b.convert_folder(sp, fid, target).is_ok() {
            self.undo = Some(snap);
            self.notify_undo(note);
            self.dirty = true;
        }
    }

    /// Refuses, with a note, to move folder `fid` to another Space while an agent's run over it
    /// is going: its pages would reload mid-run in the other Space's cookie jar, under other
    /// sign-ins. Once handed back it moves like any folder (through the jar move). True when
    /// refused.
    pub(crate) fn refuse_moving_a_run(&mut self, fid: FolderId) -> bool {
        let Some((name, agent)) = self
            .b
            .spaces
            .iter()
            .find_map(|sp| sp.folder(fid))
            .filter(|f| f.agent_running())
            .map(|f| (f.name.clone(), f.owner.as_ref().map(|o| lointain_core::agent_row::called_within(&o.agent).to_string()).unwrap_or_default()))
        else {
            return false;
        };
        self.notify(format!("“{name}” stays in this Space while {agent} works in it: it can move once handed back"));
        true
    }

    pub fn move_folder_to_space(&mut self, fid: FolderId, dst: SpaceId) {
        let Some(dst_name) = self.b.space(dst).map(|s| s.name.clone()) else { return };
        if self.b.folder_space(fid) != Some(dst) && self.refuse_moving_a_run(fid) {
            return;
        }
        let tabs: Vec<TabId> = self.b.spaces.iter().find_map(|sp| sp.folder(fid)).map(|f| f.tabs.clone()).unwrap_or_default();
        if self.hold_move(crate::jars::MoveOp::MenuFolder(fid, dst), &tabs, dst) {
            return;
        }
        let open_page = self.b.spaces.iter().filter_map(|sp| sp.folder(fid)).any(|f| f.tabs.iter().any(|t| self.pages.is_live(*t)));
        let note = self.moved_note(format!("Moved to {dst_name}"), dst, open_page);
        let snap = self.snapshot_undo(note.clone(), None);
        let had_page = self.b.current().active.is_some();
        if self.b.move_folder_to_space(fid, dst).is_ok() {
            // Its pages lived in the old space's cookie jar: they open again in this one's.
            self.rehome_pages();
            self.undo = Some(snap);
            self.notify_undo(note);
            self.dirty = true;
            self.keys_to_page(had_page);
        }
    }

    /// The person took folder `fid` over: an agent's run over it ends. Its token stops working,
    /// and a run still going is handed back first, so the Undo or an archive of the folder brings
    /// it back waiting for the person, never as a run with no agent behind it.
    pub fn end_run(&mut self, fid: FolderId) {
        self.runs.end(fid);
        // A task still going when its run ends was stopped by whatever ended it.
        self.b.stop_running_task(fid);
        if let Some(sp) = self.b.folder_space(fid)
            && self.b.space(sp).and_then(|x| x.folder(fid)).is_some_and(|f| f.agent_running())
        {
            let _ = self.b.hand_back_folder(sp, fid);
        }
        crate::agent_rows::settle(self);
    }

    /// Hands back every folder that shows a run going with no live token (brought back by an
    /// Undo or a restore), so it waits for the person.
    pub fn settle_runs(&mut self) {
        if self.runs.settle(&mut self.b) {
            self.dirty = true;
        }
    }

    pub fn dissolve_folder(&mut self, fid: FolderId) {
        self.end_run(fid);
        let sp = self.b.active_space;
        let Some(name) = self.b.current().folder(fid).map(|f| f.name.clone()) else { return };
        let note = format!("Ungrouped “{name}”");
        let snap = self.snapshot_undo(note.clone(), None);
        if self.b.dissolve_folder(sp, fid).is_ok() {
            self.undo = Some(snap);
            self.notify_undo(note);
            self.dirty = true;
        }
    }

    pub fn open_all_in_folder(&mut self, fid: FolderId) {
        let sp = self.b.active_space;
        let snap = self.snapshot_undo("Folder opened", None);
        if let Ok(members) = self.b.open_all_in_folder(sp, fid)
            && !members.is_empty()
        {
            for id in members {
                if !self.is_native_tab(id) {
                    self.ensure_engine_tab(id);
                }
            }
            self.undo = Some(snap);
            self.notify_undo("Folder opened");
            if let Some(active) = self.b.current().active {
                if self.is_native_tab(active) {
                    self.engine.send(Command::FocusUi);
                } else {
                    self.ensure_engine_tab(active);
                    self.engine.send(Command::FocusPage(active.0));
                }
            }
            self.dirty = true;
        }
    }

    pub fn close_all_keeping_links(&mut self, fid: FolderId) {
        let Some(sp) = self.b.folder_space(fid) else { return };
        let snap = self.snapshot_undo("Tabs closed · Links kept", None);
        let pages = self.folder_pages(sp, fid);
        if let Ok(closed) = self.b.close_all_keeping_links(sp, fid)
            && !closed.is_empty()
        {
            self.drop_tab_pages(&closed, &pages, Went::Pages);
            self.undo = Some(snap);
            self.notify_undo("Tabs closed · Links kept");
            self.sync_focus_after_close(false);
            self.dirty = true;
        }
    }

    pub fn close_all_regular_in_folder(&mut self, fid: FolderId) {
        let Some(sp) = self.b.folder_space(fid) else { return };
        let was_private = self.b.in_private();
        let snap = self.snapshot_undo("Tabs closed", None);
        let pages = self.folder_pages(sp, fid);
        if let Ok(removed) = self.b.close_all_regular_in_folder(sp, fid)
            && !removed.is_empty()
        {
            self.drop_tab_pages(&removed, &pages, Went::Tabs);
            if was_private && self.b.private_space().and_then(|p| self.b.space(p)).is_some_and(|p| p.is_empty()) {
                self.end_private();
                return;
            }
            self.undo = Some(snap);
            self.notify_undo("Tabs closed");
            self.sync_focus_after_close(false);
            self.dirty = true;
        }
    }

    // ---- whole-folder actions: the bar, the folder menu and the CLI ---------------------------

    /// The folder a bar command acts on: the one holding the active tab.
    pub fn bar_folder(&self) -> Option<FolderId> {
        self.b.active_folder().map(|f| f.id)
    }

    /// Folder `fid`'s tabs as they are, before a step that lets them go.
    fn folder_pages(&self, sp: SpaceId, fid: FolderId) -> Vec<lointain_core::Tab> {
        self.b.space(sp).and_then(|x| x.folder(fid)).into_iter().flat_map(|f| &f.tabs).filter_map(|&t| self.b.tab(t).cloned()).collect()
    }

    /// Closes the pages of tabs the model just let go of (`pages`: its folder's tabs before), and
    /// forgets them. A page holding typed text waits to come back: with the whole folder when it
    /// went to the shelf, else as a closed tab of its own.
    fn drop_tab_pages(&mut self, ids: &[TabId], pages: &[lointain_core::Tab], went: Went) {
        for &id in ids {
            self.toast.clear_source(lointain_core::toast::ToastSource::Tab(id.0));
            if let Some((slot, tab)) = pages.iter().enumerate().find(|(_, t)| t.id == id) {
                let had_page = !url::is_native(&tab.url) && (self.pages.is_live(id) || !self.engine_live);
                let page = if had_page { self.hold_or_close(tab, slot) } else { None };
                match went {
                    Went::Tabs => self.note_closed(tab, lointain_core::TabKind::Regular, false, page),
                    Went::Pages => self.note_closed(tab, lointain_core::TabKind::Kept, true, page),
                    Went::Folder => {}
                }
            }
            self.forget_tab(id, matches!(went, Went::Pages));
        }
    }

    /// Closes every page in folder `fid`: a Regular folder's tabs go, a Kept folder's links stay.
    pub fn close_folder_tabs(&mut self, fid: FolderId) {
        let section = self.b.folder_space(fid).and_then(|sp| self.b.space(sp)).and_then(|x| x.folder(fid)).map(|f| f.section);
        match section {
            Some(Section::Kept) => self.close_all_keeping_links(fid),
            Some(Section::Regular) => self.close_all_regular_in_folder(fid),
            None => {}
        }
    }

    /// Lets folder `fid` go, kept or regular: it leaves the sidebar whole for the shelf, which
    /// brings it back whole. An agent's run over it ends. In private browsing, which leaves nothing
    /// behind, its tabs close for good.
    pub fn let_go_folder(&mut self, fid: FolderId) {
        self.end_run(fid);
        let Some(sp) = self.b.folder_space(fid) else { return };
        if self.b.space(sp).is_some_and(|x| x.private) {
            self.let_go_private_folder(sp, fid);
            return;
        }
        let Some((name, tabs)) = self.b.space(sp).and_then(|x| x.folder(fid)).map(|f| (f.name.clone(), f.tabs.clone())) else { return };
        let splits = self.b.space(sp).into_iter().flat_map(|s| &s.splits).filter(|x| tabs.contains(&x.a) || tabs.contains(&x.b)).copied().collect();
        let was_active = self.b.space(sp).and_then(|s| s.active).filter(|a| tabs.contains(a));
        let pages = self.folder_pages(sp, fid);
        let now = lointain_core::session::unix_now_secs();
        let Ok((archive, removed)) = self.b.archive_folder(sp, fid, now) else { return };
        self.drop_tab_pages(&removed, &pages, Went::Folder);
        self.held.went_with(archive);
        self.dismiss_surfaces_for_folder(fid);
        let note = format!("Let go of “{name}”");
        self.undo = Some(crate::drag::Undo { kind: crate::drag::UndoKind::ShelveFolder { archive, tabs, splits, was_active }, note: note.clone(), landed: None });
        self.notify_undo(note);
        self.sync_focus_after_close(false);
        self.dirty = true;
    }

    fn let_go_private_folder(&mut self, sp: SpaceId, fid: FolderId) {
        let Some((folder, position)) = self.b.folder_snapshot(sp, fid) else { return };
        let pages = self.folder_pages(sp, fid);
        let Ok(removed) = self.b.remove_folder_and_tabs(sp, fid) else { return };
        self.drop_tab_pages(&removed, &pages, Went::Tabs);
        self.dismiss_surfaces_for_folder(fid);
        if self.b.space(sp).is_some_and(|p| p.is_empty()) {
            self.end_private();
            return;
        }
        let note = format!("Closed “{}”", folder.name);
        self.undo = Some(crate::drag::Undo { kind: crate::drag::UndoKind::LetGoFolder { space: sp, folder: Box::new(folder), position }, note: note.clone(), landed: None });
        self.notify_undo(note);
        self.sync_focus_after_close(false);
        self.dirty = true;
    }

    /// Deletes a folder from the shelf for good, with any page of it still waiting.
    pub fn delete_let_go_folder(&mut self, id: lointain_core::ArchiveId) -> bool {
        let Some(name) = self.forget_let_go_folder(id) else { return false };
        self.notify(format!("Deleted “{name}” for good"));
        true
    }

    /// A folder leaves the shelf for good, by hand or because its time is up. Its name.
    pub(crate) fn forget_let_go_folder(&mut self, id: lointain_core::ArchiveId) -> Option<String> {
        let gone = self.b.delete_archived_folder(id).ok()?;
        self.release_held_of(id);
        self.schedule_icon_prune();
        self.dirty = true;
        Some(gone.folder.name)
    }

    /// Brings a folder back from the shelf into its space (or the current one) and shows it.
    pub fn restore_archived_folder(&mut self, id: lointain_core::ArchiveId) {
        let cur = self.b.active_space;
        let Ok((into, fid, tabs)) = self.b.restore_archived_folder(id, cur) else { return };
        self.bring_back_shelved(id, &tabs);
        self.settle_runs();
        let name = self.b.space(into).and_then(|s| s.folder(fid)).map(|f| f.name.clone()).unwrap_or_default();
        if into != cur {
            self.switch_space(into);
        }
        self.notify_success(format!("Restored “{name}”"));
        self.dirty = true;
    }

    /// Shows two of folder `fid`'s open tabs side by side.
    pub fn split_in_folder(&mut self, fid: FolderId) {
        let Some(sp) = self.b.folder_space(fid) else { return };
        match self.b.split_in_folder(sp, fid) {
            Ok((a, b)) => {
                self.dismiss_for_teardown(crate::surfaces::Teardown::TabNavigate);
                self.ensure_engine_tab(a);
                self.ensure_engine_tab(b);
                self.engine.send(Command::FocusPage(b.0));
                self.dirty = true;
            }
            Err(lointain_core::Refused::TooFewTabs) => self.notify("A split needs two open tabs in this folder"),
            Err(_) => {}
        }
    }

    /// Duplicates folder `fid` right below itself, with Undo.
    pub fn duplicate_folder(&mut self, fid: FolderId) {
        let Some(sp) = self.b.folder_space(fid) else { return };
        let name = self.b.space(sp).and_then(|x| x.folder(fid)).map(|f| f.name.clone()).unwrap_or_default();
        let note = format!("Duplicated “{name}”");
        let snap = self.snapshot_undo(note.clone(), None);
        if self.b.duplicate_folder(sp, fid).is_ok() {
            self.undo = Some(snap);
            self.notify_undo(note);
            self.dirty = true;
        }
    }

    /// Gives folder `fid` a colour (`None`: its space's), with Undo.
    pub fn set_folder_colour(&mut self, fid: FolderId, color: Option<lointain_core::SpaceColor>) {
        let Some(sp) = self.b.folder_space(fid) else { return };
        // The change shows at once and the same picker takes it back: no notice, as for a space.
        if self.b.set_folder_color(sp, fid, color).is_ok() {
            self.dirty = true;
        }
    }

    /// Runs a whole-folder command on folder `fid` (from the bar, its scope or its menu).
    pub fn run_folder_action(&mut self, fid: FolderId, a: Action, tx: &mut Tx) {
        match a {
            Action::KeepFolder => self.toggle_keep_folder(fid),
            Action::ReleaseFolder => self.convert_folder(fid, Section::Regular),
            Action::CloseFolderTabs => self.close_folder_tabs(fid),
            Action::LetGoFolder => self.let_go_folder(fid),
            Action::SplitInFolder => self.split_in_folder(fid),
            Action::DuplicateFolder => self.duplicate_folder(fid),
            Action::SearchInFolder => self.open_folder_scope(fid, tx),
            Action::FolderColour => self.open_folder_colour(fid, tx),
            _ => {}
        }
    }

    /// Opens the bar searching only folder `fid` ("Search in this folder").
    pub fn open_folder_scope(&mut self, fid: FolderId, tx: &mut Tx) {
        if self.b.current().folder(fid).is_none() {
            return;
        }
        if (!self.bar.open || self.bar.mode == BarMode::Find) && !self.try_open_bar(BarMode::NewTab, tx) {
            return;
        }
        self.enter_folder_scope(fid);
        tx.instant();
    }

    /// Opens the bar's colour picker for folder `fid` (from its menu or the bar).
    pub fn open_folder_colour(&mut self, fid: FolderId, tx: &mut Tx) {
        if self.b.current().folder(fid).is_none() {
            return;
        }
        if (!self.bar.open || self.bar.mode == BarMode::Find) && !self.try_open_bar(BarMode::NewTab, tx) {
            return;
        }
        self.colour_folder = Some(fid);
        self.enter_command_scope(CommandScope::FolderColour);
        tx.instant();
    }

    /// Drops all per-tab runtime state for `id`. Pass `keep_icon = true` when a kept or pinned
    /// tab's page closed while its link remains in the sidebar.
    pub(crate) fn forget_tab(&mut self, id: TabId, keep_icon: bool) {
        self.pages.remove(id);
        if !keep_icon {
            self.favicons.remove(&id);
            self.favicon_origin.remove(&id);
        }
        self.hinted.retain(|(t, _)| *t != id);
        self.link_status.clear_tab(id);
        crate::find::on_page_gone(self, id);
        self.forget_tab_visits(id);
        if self.hovered == Some(id) {
            self.hovered = None;
        }
        if self.focused_tab == Some(id) {
            self.focused_tab = None;
        }
        self.dismiss_surfaces_for_tab(id);
        self.sleep.forget(id);
        self.audio.forget_tab(id);
        crate::ipc::on_closed(self, id.0);
    }
}
