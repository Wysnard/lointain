use super::*;

impl State {
    // ---- command bar ------------------------------------------------------------------------

    /// The active inline host completion from visited history, if any.
    /// Active when typing at the end of the input with no selection, not dismissed by Backspace,
    /// and in a bar mode that opens pages/searches.
    pub fn inline_completion(&self) -> Option<commands::Completion> {
        if !self.bar.open
            || self.bar.scope.is_some()
            || self.bar.completion_dismissed
            || !matches!(self.bar.mode, BarMode::NewTab | BarMode::Edit | BarMode::NewSplit)
        {
            return None;
        }
        let q = &self.bar.query;
        if q.anchor != q.text.len() || q.focus != q.text.len() {
            return None;
        }
        // An exact Space name (e.g. "Work") always keeps Web Search selected on row 0 and the
        // matching Space on row 1 rather than hijacking row 0 with a history host completion.
        if self.b.spaces.iter().any(|s| !s.private && s.name.trim().eq_ignore_ascii_case(q.text.trim())) {
            return None;
        }
        commands::inline_completion(&q.text, &self.history)
    }

    /// Follow-up rows when the command bar is locked inside a Tab `BarScope`.
    pub fn scope_items(&self) -> Vec<FollowupItem> {
        let Some(sc) = &self.bar.scope else { return vec![] };
        let filter = &self.bar.query.text;
        match sc {
            BarScope::SearchPicker => scope::search_picker_followups(
                filter,
                &self.bar.saved_query,
                &self.config.search.name,
                &self.config.search.url,
                self.b.in_private(),
                self.b.current().active.is_some(),
            ),
            BarScope::SearchQuery { target } => scope::search_query_followups(
                *target,
                filter,
                &self.config.search.name,
                &self.config.search.url,
            ),
            BarScope::Command(CommandScope::NewSpace) => scope::new_space_followups(&self.b, filter),
            BarScope::Command(CommandScope::RenameSpace { space, .. }) => scope::rename_space_followups(&self.b, *space, filter),
            BarScope::Command(CommandScope::NewKeptFolder) => scope::new_folder_followups(&self.b, true, filter),
            BarScope::Command(CommandScope::NewRegularFolder) => scope::new_folder_followups(&self.b, false, filter),
            BarScope::Command(CommandScope::Appearance) => crate::appearance::scope_items(self),
            BarScope::Command(CommandScope::SplitWith) => scope::split_with_followups(&self.b, filter),
            BarScope::Command(CommandScope::NewTabInSplit) => scope::new_tab_in_split_followups(filter, &self.config.search.name, &self.config.search.url),
            BarScope::Command(CommandScope::MoveTab) => scope::move_tab_followups(&self.b, filter),
            BarScope::Command(CommandScope::DeleteSpace) => scope::delete_space_followups(&self.b, filter),
            BarScope::Command(CommandScope::ArchiveSpace { space, .. }) => scope::archive_space_followups(&self.b, *space, filter),
            BarScope::Command(CommandScope::ArchivedSpaces) => scope::archived_spaces_followups(&self.b, filter),
            BarScope::Command(CommandScope::DeleteArchivedSpace(id)) => scope::delete_archived_space_followups(&self.b, *id, filter),
            BarScope::Command(CommandScope::Zoom) => scope::zoom_followups(filter),
            BarScope::Command(CommandScope::Spaces) => scope::space_followups(&self.b, filter),
            BarScope::Command(CommandScope::Extensions) => {
                let popover_mode = self.config.sidebar.extension_open.eq_ignore_ascii_case("popover");
                let mut rows: Vec<FollowupItem> = crate::extensions::commands(self)
                    .into_iter()
                    .map(|m| {
                        let open_tab = crate::extensions::id_for_command(self, &m.id)
                            .and_then(|id| crate::extensions::existing_tab_in_space(self, id))
                            .is_some();
                        let subtitle = if open_tab {
                            "Switch to open extension tab"
                        } else if popover_mode {
                            "Open extension popup"
                        } else {
                            "Open extension page"
                        };
                        FollowupItem {
                            kind: commands::Kind::Command,
                            title: m.title,
                            subtitle: subtitle.into(),
                            action_label: if open_tab { "Switch" } else { "Open" },
                            target: FollowupTarget::Mod(m.id),
                            badge: open_tab.then_some("Tab open"),
                            group: Some("EXTENSIONS"),
                            danger: false,
                        }
                    })
                    .collect();
                if rows.is_empty() {
                    rows.push(FollowupItem {
                        kind: commands::Kind::Command,
                        title: "No extensions installed yet".into(),
                        subtitle: "Get one from the Chrome Web Store, or load an unpacked folder".into(),
                        action_label: "Manage",
                        target: FollowupTarget::Action(Action::Extensions),
                        badge: None,
                        group: Some("EXTENSIONS"),
                        danger: false,
                    });
                }
                // Settings → Extensions is the one manager; its everyday controls are here too.
                rows.push(FollowupItem {
                    kind: commands::Kind::Command,
                    title: Action::Extensions.title().into(),
                    subtitle: "Settings → Extensions".into(),
                    action_label: "Open",
                    target: FollowupTarget::Action(Action::Extensions),
                    badge: None,
                    group: Some("MANAGE"),
                    danger: false,
                });
                if let Some(snap) = &self.ext_bridge.snapshot {
                    for it in snap.items.iter().filter(|i| i.can_toggle()) {
                        let on = it.enabled();
                        rows.push(FollowupItem {
                            kind: commands::Kind::Command,
                            title: format!("{} {}", if on { "Turn off" } else { "Turn on" }, it.name),
                            subtitle: it.summary(),
                            action_label: if on { "Turn off" } else { "Turn on" },
                            target: FollowupTarget::Mod(format!("{}{}", crate::ext_manager::BAR_TOGGLE, it.id)),
                            badge: None,
                            group: Some("MANAGE"),
                            danger: false,
                        });
                    }
                    rows.push(FollowupItem {
                        kind: commands::Kind::Command,
                        title: Action::ExtensionDeveloperMode.title().into(),
                        subtitle: if snap.developer_mode { "On: reload, inspect, errors" } else { "Off" }.into(),
                        action_label: if snap.developer_mode { "Turn off" } else { "Turn on" },
                        target: FollowupTarget::Action(Action::ExtensionDeveloperMode),
                        badge: None,
                        group: Some("MANAGE"),
                        danger: false,
                    });
                }
                rows.push(FollowupItem {
                    kind: commands::Kind::Command,
                    title: Action::ExtensionShortcuts.title().into(),
                    subtitle: "Settings → Extensions → Keyboard shortcuts".into(),
                    action_label: "Open",
                    target: FollowupTarget::Action(Action::ExtensionShortcuts),
                    badge: None,
                    group: Some("MANAGE"),
                    danger: false,
                });
                rows.push(FollowupItem {
                    kind: commands::Kind::Command,
                    title: Action::LoadExtension.title().into(),
                    subtitle: "Choose a folder; Chromium loads it now".into(),
                    action_label: "Open",
                    target: FollowupTarget::Action(Action::LoadExtension),
                    badge: Some("Load"),
                    group: Some("MANAGE"),
                    danger: false,
                });
                scope::filter_followups(rows, filter)
            }
            BarScope::Command(CommandScope::Settings) => scope::settings_followups(&self.config, filter),
            BarScope::Command(CommandScope::SettingEdit(key)) => scope::setting_edit_followups(&self.config, *key, filter),
            BarScope::Command(CommandScope::Shortcuts) => scope::shortcuts_followups(&self.keymap, filter),
            BarScope::Command(CommandScope::ShortcutEdit(id)) => scope::shortcut_edit_followups(&self.keymap, *id, filter),
            BarScope::Command(CommandScope::ResetSettings) => scope::reset_settings_followups(filter),
            BarScope::Space(id) => scope::space_scope_followups(&self.b, *id, filter),
            BarScope::Folder(id) => scope::folder_scope_followups(&self.b, *id, filter),
            BarScope::Command(CommandScope::ArchivedFolders) => scope::archived_folders_followups(&self.b, filter),
            BarScope::Command(CommandScope::DeleteArchivedFolder(id)) => scope::delete_archived_folder_followups(&self.b, *id, filter),
            BarScope::Command(CommandScope::FolderColour) => crate::appearance::folder_colour_items(self, self.colour_folder.or(self.bar_folder())),
        }
    }

    fn reset_bar_input(&mut self, text: &str, sel: usize) {
        let mut q = TextEdit::new(text);
        q.focused = true;
        self.bar.last_len = text.len();
        self.bar.query = q;
        self.bar.sel = sel;
        self.bar.completion_dismissed = false;
    }

    /// Enters a Tab follow-up scope for the currently selected follow-up Command (at any row) or
    /// opens `SearchPicker` when the bar is empty and no follow-up Command is selected.
    pub fn enter_bar_scope(&mut self) -> bool {
        if !matches!(self.bar.mode, BarMode::NewTab | BarMode::Edit | BarMode::NewSplit) {
            return false;
        }
        let items = self.results();
        let selected = items.get(self.bar.sel.min(items.len().saturating_sub(1)));
        if self.b.in_private() && selected.is_some_and(|it| it.kind == commands::Kind::Space) {
            return false;
        }
        let prev_sel = self.bar.sel;
        let Some((sc, saved)) = scope::enter_scope(
            self.bar.scope.as_ref(),
            selected,
            &self.bar.query.text,
            self.bar.sel,
            self.bar.sel == 0 && self.inline_completion().is_some(),
        ) else {
            return false;
        };
        if let BarScope::Space(id) = sc
            && !self.b.space(id).is_some_and(|s| !s.private)
        {
            return false;
        }
        if self.b.in_private()
            && matches!(
                sc,
                BarScope::Command(
                    CommandScope::RenameSpace { .. }
                        | CommandScope::ArchivedSpaces
                        | CommandScope::ArchivedFolders
                        | CommandScope::DeleteArchivedFolder(_)
                        | CommandScope::ArchiveSpace { .. }
                        | CommandScope::DeleteArchivedSpace(_)
                )
            )
        {
            return false;
        }
        self.bar.scope = Some(sc.clone());
        self.bar.saved_query = saved;
        self.bar.saved_sel = prev_sel;
        self.bar.pop_swallow_repeat = false;
        if let BarScope::Command(CommandScope::RenameSpace { space, .. }) = sc {
            let sid = space.unwrap_or(self.b.active_space);
            let cur = self.b.space(sid).filter(|s| !s.private).map(|s| s.name.clone()).unwrap_or_default();
            self.reset_bar_input(&cur, 0);
            self.bar.query.set_selection(0, cur.len());
        } else {
            self.reset_bar_input("", 0);
        }
        let followups = self.scope_items();
        self.bar.sel = scope::initial_scope_sel(&sc, &followups);
        crate::suggest::clear(self);
        true
    }

    /// Enters `BarScope::Space(id)` for a non-private Space (saving the current query and selection
    /// so Escape / Backspace returns to the exact same state).
    pub fn enter_space_scope(&mut self, id: SpaceId) -> bool {
        if self.b.in_private() || !self.b.space(id).is_some_and(|s| !s.private) {
            return false;
        }
        self.bar.saved_query = self.bar.query.text.clone();
        self.bar.saved_sel = self.bar.sel;
        self.bar.scope = Some(BarScope::Space(id));
        self.bar.pop_swallow_repeat = false;
        self.reset_bar_input("", 0);
        crate::suggest::clear(self);
        true
    }

    /// Folders an agent handed back wait for an answer: on an empty bar their Keep / Let go rows
    /// lead, each saying whose run it was, so ⌘T then Enter answers it. With text typed they rank
    /// like any command, on their titles alone, so everyday words never act on them.
    fn lead_with_waiting_folders(&self, items: &mut Vec<Item>) {
        // Rows that answer a waiting folder, by any target: its own rows, the two commands, and,
        // while the active tab is inside a waiting folder, every command that acts on the active
        // tab's folder (Keep, Let go, Archive, Close all, Move to regular tabs…).
        let in_waiting = self.b.active_folder().is_some_and(|f| f.owner.as_ref().is_some_and(|o| o.done));
        let acts_on_waiting = |it: &Item| {
            matches!(&it.target, Target::Mod(m) if super::folders::is_handed_back_row(m))
                || matches!(it.target, Target::Action(Action::KeepWaitingFolder | Action::LetGoWaitingFolder))
                || (in_waiting && matches!(it.target, Target::Action(a) if commands::is_bulk_folder_action(a)))
        };
        // The active folder's own Keep / Let go read the same as its waiting row: show one.
        if in_waiting {
            let waiting_titles: Vec<String> = items.iter().filter(|it| matches!(&it.target, Target::Mod(m) if super::folders::is_handed_back_row(m))).map(|it| it.title.clone()).collect();
            items.retain(|it| !(matches!(it.target, Target::Action(a) if commands::is_bulk_folder_action(a)) && waiting_titles.contains(&it.title)));
        }
        let is_waiting = |it: &Item| matches!(&it.target, Target::Mod(m) if super::folders::is_handed_back_row(m));
        if self.bar.query.text.trim().is_empty() {
            let waiting: Vec<Item> = self
                .handed_back_commands()
                .into_iter()
                .map(|m| {
                    let subtitle = self.handed_back_subtitle(&m.id);
                    Item { kind: commands::Kind::Command, title: m.title, subtitle, target: Target::Mod(m.id), score: 0, hits: vec![] }
                })
                .collect();
            items.retain(|it| !is_waiting(it));
            items.splice(0..0, waiting);
        } else {
            for it in items.iter_mut().filter(|it| is_waiting(it)) {
                if let Target::Mod(m) = &it.target {
                    it.subtitle = self.handed_back_subtitle(m);
                }
            }
            // Nothing that acts on a waiting folder (its rows, or Keep / Let go of the waiting
            // folder) is ever first on an everyday word: Enter on "folder", "agent", "let" or
            // "kee" does what it did before any folder waited. The whole verb ("keep", "let go")
            // puts the folder's own row right after the usual first answer (Keep keeps the tab,
            // as ever); typing on into the folder's name ("keep fl") puts it first.
            let q = self.bar.query.text.trim().to_lowercase();
            let verb = ["keep", "let go"].into_iter().find(|v| q.starts_with(v));
            let starts = |it: &Item| is_waiting(it) && it.title.to_lowercase().starts_with(&q);
            let lead: Vec<Item> = if verb.is_some() { items.iter().filter(|it| starts(it)).cloned().collect() } else { vec![] };
            items.retain(|it| !lead.iter().any(|l| l.target == it.target));
            if let Some(i) = items.iter().position(|it| !acts_on_waiting(it)) {
                let first = items.remove(i);
                items.insert(0, first);
            } else if verb.is_none() {
                // Only waiting-folder rows match a word with no verb: none is offered, so Enter
                // answers nothing by accident.
                items.clear();
            }
            let past_verb = verb.is_some_and(|v| q.len() > v.len() + 1);
            let at = if past_verb { 0 } else { items.len().min(1) };
            items.splice(at..at, lead);
        }
    }

    /// Enters `BarScope::Folder(fid)`, "search in this folder", saving the query as a space scope does.
    pub fn enter_folder_scope(&mut self, fid: FolderId) -> bool {
        if self.b.current().folder(fid).is_none() {
            return false;
        }
        self.bar.saved_query = self.bar.query.text.clone();
        self.bar.saved_sel = self.bar.sel;
        self.bar.scope = Some(BarScope::Folder(fid));
        self.bar.pop_swallow_repeat = false;
        self.reset_bar_input("", 0);
        crate::suggest::clear(self);
        true
    }

    /// Enters `BarScope::SearchQuery { target }` for editing (used when pressing Tab on a
    /// `SearchPicker` row, preserving any carried query in the field).
    pub fn enter_search_query_edit(&mut self, target: lointain_core::scope::SearchTarget) {
        self.bar.scope = Some(BarScope::SearchQuery { target });
        let carry = std::mem::take(&mut self.bar.saved_query);
        self.bar.pop_swallow_repeat = false;
        self.reset_bar_input(&carry, 0);
        crate::suggest::clear(self);
    }

    /// Pops one Tab scope level (or returns to unscoped and restores the prior query).
    /// When backing out of a `SearchQuery { target }` to `SearchPicker`, keeps `sel` on that same
    /// target so pressing Enter does not silently switch engines.
    pub fn pop_bar_scope(&mut self) -> bool {
        let prev_target = match &self.bar.scope {
            Some(BarScope::SearchQuery { target }) => Some(*target),
            _ => None,
        };
        let returning_to_archived = matches!(self.bar.scope, Some(BarScope::Command(CommandScope::DeleteArchivedSpace(_))));
        let Some((next, restored, kept)) = scope::pop_scope(
            self.bar.scope.as_ref(),
            &self.bar.query.text,
            &self.bar.saved_query,
        ) else {
            return false;
        };
        self.bar.scope = next;
        self.bar.saved_query = kept;
        let restored = if returning_to_archived {
            std::mem::take(&mut self.bar.archived_filter)
        } else {
            restored
        };
        self.bar.pop_swallow_repeat = !restored.is_empty();
        self.reset_bar_input(&restored, 0);
        if self.bar.scope == Some(BarScope::SearchPicker) {
            let items = self.scope_items();
            self.bar.sel = scope::restore_picker_sel(&items, prev_target);
        } else if self.bar.scope.is_none() {
            let prev_sel = std::mem::take(&mut self.bar.saved_sel);
            let n = self.results().len();
            self.bar.sel = prev_sel.min(n.saturating_sub(1));
        }
        crate::suggest::sync(self);
        true
    }

    /// Transitions directly into a `CommandScope` without closing the command bar, clearing input
    /// and search suggestions cleanly.
    pub fn enter_command_scope(&mut self, next_cmd: CommandScope) {
        if self.b.in_private()
            && matches!(
                next_cmd,
                CommandScope::RenameSpace { .. }
                    | CommandScope::ArchivedSpaces
                    | CommandScope::ArchivedFolders
                    | CommandScope::DeleteArchivedFolder(_)
                    | CommandScope::ArchiveSpace { .. }
                    | CommandScope::DeleteArchivedSpace(_)
            )
        {
            return;
        }
        self.bar.scope = Some(BarScope::Command(next_cmd));
        self.bar.pop_swallow_repeat = false;
        if let CommandScope::RenameSpace { space, .. } = next_cmd {
            let sid = space.unwrap_or(self.b.active_space);
            let cur = self.b.space(sid).filter(|s| !s.private).map(|s| s.name.clone()).unwrap_or_default();
            self.reset_bar_input(&cur, 0);
            self.bar.query.set_selection(0, cur.len());
        } else {
            self.reset_bar_input("", 0);
        }
        crate::suggest::clear(self);
    }

    /// Enters the confirmation for forgetting an archived folder, keeping the list's filter so
    /// Cancel returns to it.
    pub fn enter_delete_archived_folder_scope(&mut self, id: ArchiveId) -> bool {
        if self.b.in_private() || !self.b.archived_folders.iter().any(|a| a.id == id) {
            return false;
        }
        self.bar.archived_filter = self.bar.query.text.clone();
        self.enter_command_scope(CommandScope::DeleteArchivedFolder(id));
        true
    }

    /// Enters the separate permanent-delete confirmation scope for an archived Space, preserving
    /// any active Archived Spaces filter text so Cancel/Escape returns to the exact filtered list.
    pub fn enter_delete_archived_scope(&mut self, id: ArchiveId) -> bool {
        if self.b.in_private() || self.b.archived_space(id).is_none() {
            return false;
        }
        self.bar.archived_filter = self.bar.query.text.clone();
        self.enter_command_scope(CommandScope::DeleteArchivedSpace(id));
        true
    }

    /// Opens the command bar directly into the Rename Space scope for `space` (used for background
    /// Spaces from the footer context menu, or when the sidebar is hidden in Focused Mode).
    pub fn open_rename_space_bar(&mut self, space: SpaceId, tx: &mut Tx) {
        if self.b.in_private() || !self.b.space(space).is_some_and(|s| !s.private) {
            return;
        }
        self.open_bar(BarMode::NewTab, tx);
        self.enter_command_scope(CommandScope::RenameSpace { space: Some(space), from_space_scope: false });
        tx.instant();
    }

    /// Opens the command bar directly into the Archive confirmation for `space` (used by sidebar
    /// Space actions and `Action::ArchiveSpace`).
    pub fn open_archive_space_confirm(&mut self, space: SpaceId, tx: &mut Tx) {
        if self.b.in_private() || !self.b.space(space).is_some_and(|s| !s.private) {
            return;
        }
        if !self.b.can_archive_normal() {
            self.notify("The last space stays: make another one first");
            return;
        }
        self.open_bar(BarMode::NewTab, tx);
        self.enter_command_scope(CommandScope::ArchiveSpace { space: Some(space), from_space_scope: false });
        tx.instant();
    }

    /// Opens the command bar directly into the searchable Archived Spaces picker.
    pub fn open_archived_spaces_picker(&mut self, tx: &mut Tx) {
        if self.b.in_private() {
            return;
        }
        self.open_bar(BarMode::NewTab, tx);
        self.enter_command_scope(CommandScope::ArchivedSpaces);
        tx.instant();
    }

    /// Executes a picked follow-up row from inside a locked `BarScope`.
    pub fn choose_followup(&mut self, item: Option<FollowupItem>, alt: bool, private: bool, tx: &mut Tx) {
        let Some(item) = item else { return };
        let in_zoom = self.bar.scope == Some(BarScope::Command(CommandScope::Zoom));
        let target = match item.target {
            FollowupTarget::Prompt => return,
            FollowupTarget::Cancel => {
                self.pop_bar_scope();
                tx.instant();
                return;
            }
            FollowupTarget::PickSearch(target) => {
                match scope::pick_search_step(target, &self.bar.saved_query, &self.config.search.name, &self.config.search.url) {
                    PickSearchOutcome::EnterQuery(next_scope) => {
                        self.bar.scope = Some(next_scope);
                        self.bar.saved_query.clear();
                        self.bar.pop_swallow_repeat = false;
                        self.reset_bar_input("", 0);
                        crate::suggest::clear(self);
                        tx.instant();
                        return;
                    }
                    PickSearchOutcome::Execute(exec) => exec,
                }
            }
            FollowupTarget::EnterScope(next_cmd) => {
                self.enter_command_scope(next_cmd);
                tx.instant();
                return;
            }
            FollowupTarget::DeleteArchivedFolder(id) => {
                // Forgotten for good; the list stays open on what is left.
                if let Ok(a) = self.b.delete_archived_folder(id) {
                    self.dirty = true;
                    self.notify(format!("Deleted “{}” for good", a.folder.name));
                }
                self.bar.archived_filter.clear();
                self.enter_command_scope(CommandScope::ArchivedFolders);
                tx.instant();
                return;
            }
            FollowupTarget::FolderAction { folder, action: Action::FolderColour } => {
                // The colour picker is a scope of its own: the bar stays open on it.
                self.open_folder_colour(folder, tx);
                return;
            }
            FollowupTarget::ConfirmDeleteArchivedSpace(id) => {
                self.delete_archived_space(id);
                self.bar.archived_filter.clear();
                self.enter_command_scope(CommandScope::ArchivedSpaces);
                tx.instant();
                return;
            }
            other => other,
        };
        // Zoom follow-up stays open so you can step zoom several times without reopening the bar.
        if in_zoom && let FollowupTarget::Action(a @ (Action::ZoomIn | Action::ZoomOut | Action::ZoomReset)) = target {
            self.run(a, tx);
            tx.instant();
            return;
        }
        let mode = self.bar.mode;
        self.close_bar(tx);
        match target {
            FollowupTarget::Prompt | FollowupTarget::Cancel | FollowupTarget::PickSearch(_) | FollowupTarget::EnterScope(_) => {}
            FollowupTarget::Search(u) => {
                if private {
                    if !self.b.in_private() {
                        self.enter_private();
                    }
                    self.open_tab(&u);
                } else if matches!(mode, BarMode::SplitWith | BarMode::NewSplit) {
                    self.open_in_split(&u);
                } else if mode == BarMode::Edit && !alt {
                    self.navigate_active(&u);
                } else {
                    self.open_tab(&u);
                }
            }
            FollowupTarget::SearchSplit(u) => {
                if private {
                    if !self.b.in_private() {
                        self.enter_private();
                    }
                    self.open_tab(&u);
                } else {
                    self.open_in_split(&u);
                }
            }
            FollowupTarget::SearchPrivate(u) => {
                if !self.b.in_private() {
                    self.enter_private();
                }
                self.open_tab(&u);
            }
            FollowupTarget::CreateSpace(name) => {
                self.b.new_space(&name);
                crate::spaces_footer::reveal_active(self);
                self.engine.send(Command::FocusUi);
                self.dirty = true;
            }
            FollowupTarget::RenameSpace { space, name } => {
                self.rename_space_to(space, &name);
            }
            FollowupTarget::CreateFolder { name, kept } => {
                let sp = self.b.active_space;
                let section = if kept { Section::Kept } else { Section::Regular };
                let snap = self.snapshot_undo("Folder saved", None);
                match self.b.create_folder(sp, &name, section, &[]) {
                    Ok(_) => {
                        self.undo = Some(snap);
                        self.notify_undo("Folder saved");
                        self.dirty = true;
                    }
                    Err(lointain_core::Refused::DuplicateFolderName) => {
                        self.notify("Choose a different folder name");
                    }
                    Err(_) => {}
                }
            }
            FollowupTarget::ConfirmDeleteSpace => self.run(Action::DeleteSpace, tx),
            FollowupTarget::ConfirmArchiveSpace(id) => self.archive_space(id),
            FollowupTarget::RestoreArchivedSpace(id) => self.restore_archived_space(id),
            FollowupTarget::RestoreArchivedFolder(id) => self.restore_archived_folder(id),
            FollowupTarget::FolderAction { folder, action } => self.run_folder_action(folder, action, tx),
            FollowupTarget::SetFolderColour { folder, color } => {
                self.colour_folder = None;
                self.set_folder_colour(folder, color);
            }
            FollowupTarget::ConfirmDeleteArchivedSpace(_) | FollowupTarget::DeleteArchivedFolder(_) => {}
            FollowupTarget::SplitWithTab(id) => self.split_with(id, lointain_core::Side::Right),
            FollowupTarget::Action(a) => self.run(a, tx),
            FollowupTarget::Mod(id) => {
                if !crate::appearance::run(self, &id)
                    && !self.run_handed_back(&id)
                    && !crate::moves::run(self, &id)
                    && !crate::extensions::run(self, &id)
                    && !crate::ext_manager::run_bar(self, &id)
                    && !crate::settings::run_bar_command(self, &id)
                {
                    self.run_mod(&id, tx);
                }
            }
            FollowupTarget::Space(id) => {
                if self.b.space(id).is_some_and(|s| !s.private) {
                    self.switch_space(id);
                }
            }
            FollowupTarget::KeepCurrentInSpace(id) => self.keep_current_in_space(id),
            FollowupTarget::MoveActiveTabToSpace(id) => self.move_active_regular_to_space(id),
            FollowupTarget::SelectTab(id) => {
                if self.b.tab(id).is_some() && self.b.is_private(id) == self.b.in_private() {
                    self.select(id);
                }
            }
            FollowupTarget::SetConfig { key, raw } => {
                let _ = crate::settings::apply_config_from_bar(self, key, &raw);
            }
            FollowupTarget::SetSearchPreset { name, url } => {
                crate::settings::select_search_preset(self, name, url);
                self.notify_success(format!("Search engine: {name}"));
            }
            FollowupTarget::SetShortcut { id, chords, replace } => {
                let _ = crate::settings::apply_shortcut_from_bar(self, id, chords, replace);
            }
            FollowupTarget::ConfirmResetSettings => {
                crate::settings::reset_all_defaults(self);
                self.notify_success("Settings reset to defaults");
            }
            FollowupTarget::ResetAllShortcuts => {
                if let Err(err) = crate::settings::reset_all_shortcuts_from_bar(self) {
                    self.warn(err);
                }
            }
        }
    }

    pub fn results(&self) -> Vec<Item> {
        self.results_with_completion().0
    }

    /// The bar's rows and, when the first row completes a visited host, that completion: what
    /// `inline_completion` would give, worked out once for both.
    pub(crate) fn results_with_completion(&self) -> (Vec<Item>, Option<commands::Completion>) {
        let q = self.bar.query.text.trim();
        let mut mods = Vec::new();
        if !q.is_empty() && self.bar.mode != BarMode::SplitWith {
            if !self.mod_commands.is_empty() {
                mods.extend(self.mod_commands.iter().cloned());
            }
            mods.extend(crate::appearance::commands(self));
            mods.extend(crate::moves::commands(self));
            mods.extend(self.handed_back_commands());
            if !self.extensions.is_empty() {
                mods.extend(crate::extensions::commands(self));
            }
            mods.extend(crate::settings::bar_commands(self));
            mods.push(ModCommand { id: KEYS_COMMAND.into(), title: "Keyboard shortcuts".into(), keywords: "keys.toml rebind hotkeys shortcuts keyboard bindings".into() });
        }
        let src = Sources {
            browser: &self.b,
            history: &self.history,
            mods: &mods,
            search_template: &self.config.search.url,
            search_name: &self.config.search.name,
            preview_pdfs: self.config.downloads.preview_pdfs,
        };
        if self.bar.mode == BarMode::SplitWith {
            return (self.split_candidates(&src), None);
        }
        let mut items = commands::rank(&self.bar.query.text, &src);
        // Clean up and rank extension rows in the command bar:
        // 1. Replace raw `chrome-extension://<hash>/...` subtitles on any `Target::Tab` row with
        //    `"Extension"` (or `"<Space> · Extension"` for tabs in another space).
        // 2. Deduplicate open extension tabs in the CURRENT space against their canonical `ext:`
        //    command row, promoting the `ext:` row into the removed tab's slot.
        // 3. When a `Target::Tab` from another space sits above its `ext:` command, promote the
        //    `ext:` command above it so Enter opens/reuses in the current space (matching the tile).
        // 4. When the query is a prefix of `"extensions"` (e.g. `"ext"`), rank installed `ext:`
        //    commands at the top in sidebar order (with any open/active extension first), above Search.
        if !self.extensions.is_empty() && !self.bar.query.text.trim().is_empty() {
            // Rewrite raw extension URL subtitles on all Tab rows.
            for it in &mut items {
                if let Target::Tab(id) = it.target
                    && let Some(t) = self.b.tab(id)
                    && crate::extensions::extension_id_of_url(&t.url).is_some()
                {
                    if t.space == self.b.active_space {
                        it.subtitle = "Extension".into();
                    } else {
                        let sp = self.b.space(t.space).map(|s| s.name.as_str()).unwrap_or("Other");
                        it.subtitle = format!("{sp} · Extension");
                    }
                }
            }
            // Deduplicate current-space extension tabs and keep `ext:` above other-space tabs.
            let mut i = 0;
            while i < items.len() {
                let tab_ext = match items[i].target {
                    Target::Tab(id) => self
                        .b
                        .tab(id)
                        .and_then(|t| crate::extensions::extension_id_of_url(&t.url).map(|eid| (eid.to_string(), t.space == self.b.active_space)))
                        .filter(|(eid, _)| self.extensions.iter().any(|e| e.id == *eid && e.page.is_some())),
                    _ => None,
                };
                if let Some((eid, in_cur)) = tab_ext {
                    if in_cur {
                        items.remove(i);
                        if let Some(cmd_pos) = items
                            .iter()
                            .position(|it| matches!(&it.target, Target::Mod(m) if crate::extensions::id_for_command(self, m) == Some(eid.as_str())))
                            && cmd_pos >= i
                        {
                            let cmd = items.remove(cmd_pos);
                            let dest = if i == 1
                                && items.first().is_some_and(|it| it.kind == lointain_core::commands::Kind::Search)
                                && cmd.score >= lointain_core::commands::WORD
                            {
                                0
                            } else {
                                i
                            };
                            items.insert(dest, cmd);
                            i += 1;
                        }
                    } else if let Some(cmd_pos) = items
                        .iter()
                        .position(|it| matches!(&it.target, Target::Mod(m) if crate::extensions::id_for_command(self, m) == Some(eid.as_str())))
                        && cmd_pos > i
                    {
                        let cmd = items.remove(cmd_pos);
                        let dest = if i == 1
                            && items.first().is_some_and(|it| it.kind == lointain_core::commands::Kind::Search)
                            && cmd.score >= lointain_core::commands::WORD
                        {
                            0
                        } else {
                            i
                        };
                        items.insert(dest, cmd);
                        i += 2;
                    } else {
                        i += 1;
                    }
                } else {
                    i += 1;
                }
            }
            // Query prefix of "extensions" (e.g. "ext", "extension"): surface installed extensions
            // first in sidebar order (active/open in current space first), above Search.
            let ql = self.bar.query.text.trim().to_lowercase();
            if ql.len() >= 3 && "extensions".starts_with(&ql) {
                let mut ext_rows: Vec<(usize, bool, bool, Item)> = vec![];
                let mut rest: Vec<Item> = Vec::with_capacity(items.len());
                for it in items {
                    if let Target::Mod(ref m) = it.target
                        && let Some(eid) = crate::extensions::id_for_command(self, m)
                    {
                        let sidebar_idx = self.extensions.iter().position(|e| e.id == eid).unwrap_or(usize::MAX);
                        let active = crate::extensions::is_active(self, eid);
                        let open = crate::extensions::existing_tab_in_space(self, eid).is_some();
                        ext_rows.push((sidebar_idx, active, open, it));
                    } else {
                        rest.push(it);
                    }
                }
                ext_rows.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then(a.0.cmp(&b.0)));
                let mut merged: Vec<Item> = ext_rows.into_iter().map(|(_, _, _, it)| it).collect();
                merged.extend(rest);
                merged.truncate(9);
                items = merged;
            }
        } else {
            for it in &mut items {
                if let Target::Tab(id) = it.target
                    && self.b.tab(id).and_then(|t| crate::extensions::extension_id_of_url(&t.url)).is_some()
                {
                    it.subtitle = "Extension".into();
                }
            }
        }
        // Hide toast commands when no toast (or no toast action) is active, and title the action
        // row after the live toast (e.g. "Retry report.pdf", "Undo: Moved to Work").
        let active_toast = self.visible_toast().cloned();
        let active_tab_id = self.b.current().active;
        let active_tab = active_tab_id.and_then(|id| self.b.tab(id));
        let active_preserved = active_tab_id.is_some_and(|id| self.b.current().is_preserved(id));
        let active_away = active_tab.is_some_and(|t| t.is_away());
        let active_kept_loose = active_tab_id.is_some_and(|id| self.b.current().kept.contains(&id));
        items.retain(|it| match &it.target {
            Target::Action(Action::DismissToast) => active_toast.is_some(),
            Target::Action(Action::ToastAction) => active_toast.as_ref().and_then(|t| t.action.as_ref()).is_some(),
            Target::Action(Action::KeepTab) => active_tab_id.is_some() && !active_kept_loose,
            Target::Action(Action::ReleaseTab) => active_preserved,
            Target::Action(Action::ReturnToOriginal) => active_away,
            Target::Action(Action::UpdateSavedUrl) => active_away,
            // Private tabs never sleep, so the private space does not offer it.
            Target::Action(Action::SleepOthers) => !self.b.in_private(),
            _ => true,
        });
        if let Some(t) = &active_toast
            && let Some(act) = &t.action
        {
            let label = match act {
                lointain_core::toast::ToastAction::Undo => format!("Undo: {}", t.message),
                lointain_core::toast::ToastAction::RetryDownload(_) => {
                    let name = t.message.trim_start_matches("Download failed · ").trim_start_matches("Download failed — ");
                    format!("Retry: {name}")
                }
                lointain_core::toast::ToastAction::RevealDownload(_) => format!("Show in Finder: {}", t.message.trim_start_matches("Downloaded ")),
                lointain_core::toast::ToastAction::ReloadPage(_) => "Reload crashed page".into(),
                lointain_core::toast::ToastAction::OpenConfig => "Open config folder".into(),
                lointain_core::toast::ToastAction::OpenSettings => "Open Settings".into(),
                lointain_core::toast::ToastAction::OpenInSpace { .. } => t.message.clone(),
            };
            for it in &mut items {
                if matches!(it.target, Target::Action(Action::ToastAction)) {
                    it.title = label.clone();
                }
            }
        }
        // Keep equal-scoring appearance rows in panel order (Grey, Blue, Pink, Green, Sand, Lilac,
        // Stone; None, Low, Medium, High) instead of alphabetical order.
        let mut i = 0;
        while i < items.len() {
            let order_of = |it: &Item| match &it.target {
                Target::Mod(m) => crate::appearance::order_key(m),
                _ => None,
            };
            if order_of(&items[i]).is_some() {
                let sc = items[i].score;
                let mut j = i + 1;
                while j < items.len() && items[j].score == sc && order_of(&items[j]).is_some() {
                    j += 1;
                }
                items[i..j].sort_by_key(order_of);
                i = j;
            } else {
                i += 1;
            }
        }
        // The private space is reached by its own command (Private browsing, ⇧⌘N), not as a
        // space named "Private" beside it.
        if let Some(p) = self.b.private_space() {
            items.retain(|it| it.target != Target::Space(p));
        }
        let open = self.b.private_space().is_some();
        if open {
            // Ending closes every private page at once: offered only when the words ask for it,
            // never as the top hit for "priv".
            let q = self.bar.query.text.to_lowercase();
            let asks_to_end = ["end", "close", "stop", "leave", "exit", "forget"].iter().any(|w| q.split_whitespace().any(|t| t.len() >= 2 && w.starts_with(t)));
            // Inside, a longer query that matches the command ("private", "incognito") offers it
            // too, below everything else.
            let inside_match = self.b.in_private() && q.trim().chars().count() >= 5;
            items.retain(|it| it.target != Target::Action(Action::EndPrivate) || asks_to_end || inside_match);
            if inside_match && !asks_to_end && let Some(i) = items.iter().position(|it| it.target == Target::Action(Action::EndPrivate)) {
                let end = items.remove(i);
                items.push(end);
            }
        } else {
            // With no private space there is nothing to end.
            items.retain(|it| it.target != Target::Action(Action::EndPrivate));
        }
        if self.b.in_private() {
            // Inside, "Private browsing" would only step back out.
            items.retain(|it| it.target != Target::Action(Action::NewPrivate));
        } else if let Some(p) = self.b.private_space().and_then(|p| self.b.space(p)) {
            let n = p.pinned.len() + p.tabs.len();
            for it in items.iter_mut().filter(|it| it.target == Target::Action(Action::NewPrivate)) {
                it.title = "Back to private browsing".into();
                it.subtitle = it.subtitle.replacen("Command", &format!("{n} private tab{}", if n == 1 { "" } else { "s" }), 1);
            }
        }
        self.lead_with_waiting_folders(&mut items);
        let mut completion = None;
        if self.bar.query.text.trim().is_empty() {
            // Nothing typed: the tabs you were just on, then a few things to do.
            for a in [Action::Appearance, Action::NewSpace, Action::OpenConfig] {
                items.push(Item { kind: commands::Kind::Command, title: a.title().into(), subtitle: "Command".into(), target: Target::Action(a), score: 0, hits: vec![] });
            }
            items.truncate(9);
        } else {
            if !self.bar.suggestions.is_empty() && !self.b.in_private() {
                commands::insert_suggestions(&mut items, &self.bar.suggestions, &self.config.search.url, &self.config.search.name);
            }
            if let Some(comp) = self.inline_completion() {
                let same = |t: &str| url::display_str(t).trim_end_matches('/').eq_ignore_ascii_case(&comp.host);
                let private = self.b.private_space();
                let inside = private.is_some_and(|p| p == self.b.active_space);
                let open_tab = self
                    .b
                    .tabs
                    .values()
                    .filter(|t| (Some(t.space) == private) == inside && same(&t.url))
                    .max_by_key(|t| (t.space == self.b.active_space, t.last_active))
                    .map(|t| t.id);
                let row0 = match open_tab {
                    Some(id) => match items.iter().position(|it| it.target == Target::Tab(id)) {
                        Some(idx) => items.remove(idx),
                        None => {
                            let t = self.b.tab(id).expect("listed tab exists");
                            Item { kind: commands::Kind::Tab, title: t.label(), subtitle: url::display(&t.url), target: Target::Tab(id), score: i64::MAX, hits: vec![] }
                        }
                    },
                    None => {
                        items.retain(|it| !matches!(&it.target, Target::Open(u) if same(u)));
                        Item { kind: commands::Kind::Open, title: comp.host.clone(), subtitle: "Open".into(), target: Target::Open(comp.url.clone()), score: i64::MAX, hits: vec![] }
                    }
                };
                completion = Some(comp);
                items.insert(0, row0);
                items.truncate(9);
            }
        }
        // Promote explicit inline `set <key> <value>` commands (and their validation hints) to
        // row 0 so pressing Enter applies the setting instead of running a web search.
        if let Some(pos) = items
            .iter()
            .position(|it| matches!(&it.target, Target::Mod(m) if m.starts_with("setting:set:") || m.starts_with("setting:err:")))
            && pos > 0
        {
            let row = items.remove(pos);
            items.insert(0, row);
        }
        // One heading per kind in the bar: rows of a kind sit together, under the top hit.
        if self.bar.mode == BarMode::Edit {
            lointain_core::duplicate::adapt_for_edit(&self.b, &self.bar.query.text, &mut items);
        }
        (commands::group_by_kind(items, self.bar_top_hit()), completion)
    }

    /// Whether the bar's first row stands apart as the top hit: when something is typed (with
    /// nothing typed the rows are simply the recent tabs, then commands).
    pub fn bar_top_hit(&self) -> bool {
        !self.bar.query.text.trim().is_empty()
    }

    /// A command's key, as keys.toml has it now ("⇧⌘N"), shown beside the row; empty for rows
    /// that are not commands or have no key.
    pub fn item_keys(&self, it: &Item) -> String {
        let id = match &it.target {
            Target::Action(a) => Some(a.id()),
            Target::Mod(m) if m == KEYS_COMMAND => Some("keys.open"),
            _ => None,
        };
        id.map(|id| self.keymap.hint(id)).unwrap_or_default()
    }

    /// "Split with…": this space's tabs but the one on screen, the most recent first, narrowed
    /// by what is typed.
    fn split_candidates(&self, src: &Sources) -> Vec<Item> {
        let active = self.b.current().active;
        let here = |t: TabId| Some(t) != active && self.b.current().contains(t);
        if self.bar.query.text.trim().is_empty() {
            let mut tabs: Vec<_> = self.b.current().ordered().filter(|t| here(*t)).filter_map(|t| self.b.tab(t)).collect();
            tabs.sort_by_key(|t| std::cmp::Reverse(t.last_active));
            return tabs
                .into_iter()
                .map(|t| Item { kind: commands::Kind::Tab, title: t.label(), subtitle: url::display(&t.url), target: Target::Tab(t.id), score: 0, hits: vec![] })
                .collect();
        }
        commands::rank(&self.bar.query.text, src).into_iter().filter(|it| matches!(it.target, Target::Tab(t) if here(t))).collect()
    }

    pub fn open_bar(&mut self, mode: BarMode, tx: &mut Tx) {
        self.close_link_preview_quiet();
        self.peek.hide_now();
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.renaming = None;
        self.clear_new_space();
        self.focused_tab = None;
        self.close_appearance();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        self.copy_hint.dismiss();
        self.return_to_appearance = false;
        self.private_info_open = false;
        let start = match mode {
            BarMode::Edit => self.b.active_tab().map(|t| t.url.clone()).unwrap_or_default(),
            BarMode::NewTab | BarMode::Find | BarMode::SplitWith | BarMode::NewSplit => String::new(),
        };
        self.engine.send(Command::ClosePopover);
        let mut q = TextEdit::new(&start);
        q.set_selection(0, start.len());
        crate::suggest::clear(self);
        self.bar = Bar {
            open: true,
            mode,
            query: q,
            sel: 0,
            opened_at: Some(std::time::Instant::now()),
            first_frame_ms: None,
            blurred: None,
            completion_dismissed: false,
            last_len: start.len(),
            suggestions: vec![],
            suggest_url: None,
            suggest_gen: self.bar.suggest_gen,
            scope: None,
            saved_query: String::new(),
            saved_sel: 0,
            archived_filter: String::new(),
            pop_swallow_repeat: false,
            last_pointer: self.bar.last_pointer,
            card_rect: None,
            sent_card_rect: self.bar.sent_card_rect,
        };
        if let Some(w) = &self.bar_window {
            crate::overlay::show(self.engine.as_mut(), w, true); // sweep: allow, needs the bar's own window (bar_window), which a headless run has none of; check-live-focus.sh run 2 opens the bar over the page
        } else if crate::ensure_overlay(self, crate::Overlay::Bar, tx) {
            // Start creating the bar window on the same frame as ⌘T/⌘L (not the next poll) and
            // show it immediately if its native window number is already ready.
            self.bar_overlay_pending = true;
            if let Some(w) = &self.bar_window
                && let Some(n) = w.window_number()
            {
                self.bar_overlay_pending = false;
                self.engine.host(lointain_engine::seam::Host::ExcludeFromParent(n)); // sweep: allow, needs the bar's own window (bar_window), which a headless run has none of
                crate::overlay::show(self.engine.as_mut(), w, true); // sweep: allow, needs the bar's own window (bar_window), which a headless run has none of
            }
        }
        tx.animated();
    }

    pub fn close_bar(&mut self, tx: &mut Tx) {
        if !self.bar.open {
            return;
        }
        self.bar.open = false;
        self.bar.card_rect = None;
        crate::bar::sync_card_rect(self);
        self.bar.scope = None;
        self.colour_folder = None;
        self.bar.saved_query.clear();
        self.bar.saved_sel = 0;
        self.bar.archived_filter.clear();
        self.bar.pop_swallow_repeat = false;
        crate::suggest::clear(self);
        if std::mem::take(&mut self.return_to_appearance) {
            self.appearance_open = true;
        } else if std::mem::take(&mut self.appearance_revealed_sidebar) {
            self.landed = None;
            self.sidebar = false;
            self.sidebar_anim = None;
        }
        if let Some(w) = &self.bar_window {
            crate::overlay::show(self.engine.as_mut(), w, false); // sweep: allow, needs the bar's own window (bar_window), which a headless run has none of; check-live-focus.sh run 2 opens the bar over the page
        }
        if let Some(t) = self.b.current().active
            && !self.is_native_tab(t)
        {
            self.engine.send(Command::FocusPage(t.0));
        } else {
            self.engine.send(Command::FocusUi);
        }
        tx.animated();
    }

    pub fn choose(&mut self, item: Option<Item>, alt: bool, tx: &mut Tx) {
        let mode = self.bar.mode;
        // Choosing a `setting:open:<key>` row enters that setting's edit scope in place without closing the bar.
        if let Some(ref it) = item
            && let Target::Mod(ref id) = it.target
            && let Some(key) = crate::settings::bar_open_key(id)
        {
            self.bar.saved_query = self.bar.query.text.clone();
            self.bar.saved_sel = self.bar.sel;
            self.enter_command_scope(CommandScope::SettingEdit(key));
            tx.instant();
            return;
        }
        if let Some(ref it) = item
            && let Target::Action(Action::NewKeptFolder | Action::NewRegularFolder) = it.target
        {
            self.bar.saved_query = self.bar.query.text.clone();
            self.bar.saved_sel = self.bar.sel;
            let cs = if matches!(it.target, Target::Action(Action::NewKeptFolder)) {
                CommandScope::NewKeptFolder
            } else {
                CommandScope::NewRegularFolder
            };
            self.enter_command_scope(cs);
            tx.instant();
            return;
        }
        if let Some(ref it) = item
            && let Target::Action(Action::ArchivedSpaces) = it.target
            && !self.b.in_private()
        {
            self.bar.saved_query = self.bar.query.text.clone();
            self.bar.saved_sel = self.bar.sel;
            self.enter_command_scope(CommandScope::ArchivedSpaces);
            tx.instant();
            return;
        }
        if let Some(ref it) = item
            && let Target::Action(Action::RenameSpace) = it.target
            && !self.b.in_private()
        {
            self.bar.saved_query = self.bar.query.text.clone();
            self.bar.saved_sel = self.bar.sel;
            let cur = self.b.active_space;
            self.enter_command_scope(CommandScope::RenameSpace { space: Some(cur), from_space_scope: false });
            tx.instant();
            return;
        }
        if let Some(ref it) = item
            && let Target::Action(Action::ArchiveSpace) = it.target
            && !self.b.in_private()
        {
            self.bar.saved_query = self.bar.query.text.clone();
            self.bar.saved_sel = self.bar.sel;
            let cur = self.b.active_space;
            self.enter_command_scope(CommandScope::ArchiveSpace { space: Some(cur), from_space_scope: false });
            tx.instant();
            return;
        }
        if let Some(ref it) = item
            && let Target::Space(id) = it.target
            && id == self.b.active_space
            && self.enter_space_scope(id)
        {
            tx.instant();
            return;
        }
        let reopen_panel = self.return_to_appearance && item.as_ref().is_some_and(|it| matches!(&it.target, Target::Mod(id) if id.starts_with("look:own:")));
        if !reopen_panel {
            self.return_to_appearance = false;
        }
        self.close_bar(tx);
        let Some(item) = item else { return };
        let splitting = matches!(mode, BarMode::SplitWith | BarMode::NewSplit);
        match item.target {
            Target::Tab(id) if splitting && Some(id) != self.b.current().active => self.split_with(id, lointain_core::Side::Right),
            Target::Tab(id) => self.select(id),
            Target::Open(u)
                if !self.config.downloads.preview_pdfs
                    && url::is_file(&u)
                    && url::is_pdf_url(&u) =>
            {
                if let Some(path) = url::file_path_from_url(&u) {
                    crate::downloads::open(&path);
                }
            }
            Target::Open(u) | Target::Search(u) if splitting => self.open_in_split(&u),
            Target::Open(u) | Target::Search(u) => {
                if mode == BarMode::Edit && !alt {
                    self.navigate_active(&u)
                } else {
                    self.open_tab(&u)
                }
            }
            Target::Action(a) => self.run(a, tx),
            Target::Mod(id) if id == KEYS_COMMAND => {
                self.open_settings_section(crate::settings::Section::Shortcuts);
                tx.focus_when_shown("settings-search", false);
            }
            Target::Mod(id) => {
                if !crate::appearance::run(self, &id)
                    && !self.run_handed_back(&id)
                    && !crate::moves::run(self, &id)
                    && !crate::extensions::run(self, &id)
                    && !crate::settings::run_bar_command(self, &id)
                {
                    self.run_mod(&id, tx)
                }
            }
            Target::Space(id) => {
                if self.b.space(id).is_some_and(|s| !s.private) {
                    self.switch_space(id);
                }
            }
        }
    }

    /// Keeps the current space's active page in `target` (preserving the original tab in its
    /// space when keeping into another Space, promoting in-place when keeping a regular tab in the
    /// current Space, never duplicating an existing kept link, never crossing the private line, and
    /// refusing internal/non-keepable URLs or stale targets safely).
    pub fn keep_current_in_space(&mut self, target: SpaceId) {
        let Some(sp_name) = self
            .b
            .space(target)
            .filter(|s| !s.private && s.private == self.b.in_private())
            .map(|s| s.name.clone())
        else {
            return;
        };
        let Some(active_id) = self.b.current().active else { return };
        let Some((url, title)) = self.b.tab(active_id).map(|t| (t.url.clone(), t.label())) else { return };
        if !scope::is_keepable_url(&url) || self.b.has_kept_url(target, &url) {
            return;
        }
        if target == self.b.active_space && self.b.current().tab_kind(active_id) == Some(lointain_core::TabKind::Regular) {
            self.keep_tab(active_id);
            return;
        }
        let note = format!("Kept in {sp_name}");
        let snap = self.snapshot_undo(note.clone(), None);
        if self.b.add_kept_link(target, &url, &title, None, None).is_ok() {
            self.undo = Some(snap);
            self.notify_undo(note);
            self.dirty = true;
        }
    }

    /// Moves the current space's active regular tab to `target` (preserving Regular tier and
    /// offering Undo, refusing non-regular tabs, same-space, cross-private, or stale targets).
    pub fn move_active_regular_to_space(&mut self, target: SpaceId) {
        if target == self.b.active_space {
            return;
        }
        if !self.b.space(target).is_some_and(|s| !s.private && s.private == self.b.in_private()) {
            return;
        }
        let Some(tab_id) = self.b.current().active else { return };
        if self.b.current().tab_kind(tab_id) != Some(lointain_core::TabKind::Regular) {
            return;
        }
        self.drop_tab(tab_id, crate::drag::Spot::Space(target));
    }
}
