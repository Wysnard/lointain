use super::*;

/// A tab preserved inside an archived space (keeping its open/closed state and preserved origin).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchivedTab {
    pub url: String,
    pub title: String,
    pub open: bool,
    pub saved_url: Option<String>,
    pub saved_title: Option<String>,
}

/// A collapsible single-level folder preserved inside an archived space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchivedFolder {
    pub name: String,
    pub section: Section,
    pub open: bool,
    pub tabs: Vec<ArchivedTab>,
}

/// A split pair preserved inside an archived space, indexed in `Space::ordered()` order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArchivedSplit {
    pub a: usize,
    pub b: usize,
    pub axis: Axis,
    pub share: u16,
}

/// A normal space stowed out of active browsing and search until explicitly restored or deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchivedSpace {
    pub id: ArchiveId,
    pub name: String,
    pub hue: usize,
    pub color: Option<String>,
    pub pinned: Vec<ArchivedTab>,
    pub kept: Vec<ArchivedTab>,
    pub folders: Vec<ArchivedFolder>,
    pub tabs: Vec<ArchivedTab>,
    pub active: Option<usize>,
    pub splits: Vec<ArchivedSplit>,
    pub archived_at: u64,
    /// The space's cookie jar, kept while it is archived: restoring it keeps its logins.
    pub jar: crate::model::JarId,
}

impl ArchivedSpace {
    /// The archived space's colour: the one it picked, else its palette colour in `theme`.
    pub fn color<'a>(&'a self, theme: &'a crate::theme::Theme) -> &'a str {
        self.color.as_deref().unwrap_or_else(|| theme.space_color(self.hue))
    }

    /// Regular tabs (loose + inside regular folders).
    pub fn regular_tab_count(&self) -> usize {
        self.tabs.len()
            + self
                .folders
                .iter()
                .filter(|f| f.section == Section::Regular)
                .map(|f| f.tabs.len())
                .sum::<usize>()
    }

    /// Preserved links (pinned tiles + loose kept links + inside kept folders).
    pub fn kept_link_count(&self) -> usize {
        self.pinned.len()
            + self.kept.len()
            + self
                .folders
                .iter()
                .filter(|f| f.section == Section::Kept)
                .map(|f| f.tabs.len())
                .sum::<usize>()
    }

    /// Total folders in this archived space.
    pub fn folder_count(&self) -> usize {
        self.folders.len()
    }

    /// Total tabs across pinned, kept, folders, and regular lists.
    pub fn total_tab_count(&self) -> usize {
        self.regular_tab_count() + self.kept_link_count()
    }

    /// Tabs in exact `Space::ordered()` order (pinned, loose kept, kept folders, regular folders, loose regular).
    pub fn ordered(&self) -> impl Iterator<Item = &ArchivedTab> + '_ {
        self.pinned
            .iter()
            .chain(self.kept.iter())
            .chain(self.folders.iter().filter(|f| f.section == Section::Kept).flat_map(|f| f.tabs.iter()))
            .chain(self.folders.iter().filter(|f| f.section == Section::Regular).flat_map(|f| f.tabs.iter()))
            .chain(self.tabs.iter())
    }

    /// Compact truthful summary matching the archived Spaces picker (`"3 tabs · 2 kept links"`).
    pub fn counts_label(&self) -> String {
        format_space_counts(self.regular_tab_count(), self.kept_link_count(), self.folder_count())
    }
}

impl Browser {
    pub fn archived_space(&self, id: ArchiveId) -> Option<&ArchivedSpace> {
        self.archived.iter().find(|a| a.id == id)
    }

    /// Appends a persisted archived space during session restore, preserving its stable `ArchiveId`
    /// when non-zero and unique, and advancing `next_id` past it.
    pub(crate) fn push_restored_archive(&mut self, mut arch: ArchivedSpace) {
        let taken = arch.id.0 == 0 || self.archived.iter().any(|a| a.id == arch.id);
        if taken {
            arch.id = ArchiveId(self.fresh());
        } else if arch.id.0 >= self.next_id {
            self.next_id = arch.id.0 + 1;
        }
        self.archived.push(arch);
    }

    fn snapshot_archived_tab(&self, id: TabId, preserved: bool) -> ArchivedTab {
        let t = self.tab(id).expect("listed tab exists");
        if preserved {
            let saved_url = t.saved_url.clone().filter(|u| u != &t.url);
            let saved_title = t.saved_title.clone().filter(|st| st != &t.title);
            ArchivedTab { url: t.url.clone(), title: t.title.clone(), open: t.open, saved_url, saved_title }
        } else {
            ArchivedTab { url: t.url.clone(), title: t.title.clone(), open: true, saved_url: None, saved_title: None }
        }
    }

    /// Archives a normal space: removes it and its tabs from active browsing and stores its complete
    /// layout, URLs, original kept/pin metadata, open/closed flags, folders and collapse state,
    /// splits, colour, and active selection in `self.archived`.
    ///
    /// Refuses (`AcrossPrivate`) for the private space and (`LastSpace`) for the final normal space.
    /// Returns `(archive_id, closed_tabs, original_space_index)`.
    pub fn archive_space(&mut self, id: SpaceId, archived_at: u64) -> Result<(ArchiveId, Vec<TabId>, usize), Refused> {
        let aid = ArchiveId(self.fresh());
        let (closed, orig_idx) = self.archive_space_inner(id, aid, archived_at, None)?;
        Ok((aid, closed, orig_idx))
    }

    /// Re-archives an active normal space under a specific `archive_id` and optional archive position
    /// (used for Undo of Restore so archive identity and ordering remain stable).
    pub fn archive_space_with_id(
        &mut self,
        id: SpaceId,
        archive_id: ArchiveId,
        archived_at: u64,
        insert_archive_at: Option<usize>,
    ) -> Result<Vec<TabId>, Refused> {
        let aid = if archive_id.0 == 0 || self.archived.iter().any(|a| a.id == archive_id) {
            ArchiveId(self.fresh())
        } else {
            if archive_id.0 >= self.next_id {
                self.next_id = archive_id.0 + 1;
            }
            archive_id
        };
        let (closed, _) = self.archive_space_inner(id, aid, archived_at, insert_archive_at)?;
        Ok(closed)
    }

    fn archive_space_inner(
        &mut self,
        id: SpaceId,
        aid: ArchiveId,
        archived_at: u64,
        insert_archive_at: Option<usize>,
    ) -> Result<(Vec<TabId>, usize), Refused> {
        let sp = self.space(id).ok_or(Refused::NoSuchSpace)?;
        if sp.private {
            return Err(Refused::AcrossPrivate);
        }
        if !self.can_archive_normal() {
            return Err(Refused::LastSpace);
        }
        let folders = sp
            .folders_in(Section::Kept)
            .chain(sp.folders_in(Section::Regular))
            .map(|f| ArchivedFolder {
                name: f.name.clone(),
                section: f.section,
                open: f.open,
                tabs: f.tabs.iter().map(|&tid| self.snapshot_archived_tab(tid, f.section == Section::Kept)).collect(),
            })
            .collect();
        let archived_space = ArchivedSpace {
            id: aid,
            name: sp.name.clone(),
            hue: sp.hue,
            color: sp.color.clone(),
            pinned: sp.pinned.iter().map(|&tid| self.snapshot_archived_tab(tid, true)).collect(),
            kept: sp.kept.iter().map(|&tid| self.snapshot_archived_tab(tid, true)).collect(),
            folders,
            tabs: sp.tabs.iter().map(|&tid| self.snapshot_archived_tab(tid, false)).collect(),
            active: sp.active.and_then(|a| sp.ordered().position(|t| t == a)),
            splits: sp
                .splits
                .iter()
                .filter_map(|spl| {
                    let at = |tid| sp.ordered().position(|t| t == tid);
                    Some(ArchivedSplit { a: at(spl.a)?, b: at(spl.b)?, axis: spl.axis, share: spl.share })
                })
                .collect(),
            archived_at,
            jar: sp.jar,
        };
        let i = self.spaces.iter().position(|s| s.id == id).expect("checked");
        let s = self.spaces.remove(i);
        let closed: Vec<TabId> = s.ordered().collect();
        for t in &closed {
            self.tabs.remove(t);
        }
        if self.active_space == id {
            self.active_space = self.spaces[i.min(self.spaces.len() - 1)].id;
            if self.current().private {
                self.active_space = self.spaces.iter().rev().find(|s| !s.private).expect("a normal space stays").id;
            }
        }
        if self.private_return == Some(id) {
            self.private_return = self.spaces.iter().find(|s| !s.private).map(|s| s.id);
        }
        match insert_archive_at {
            Some(pos) => self.archived.insert(pos.min(self.archived.len()), archived_space),
            None => self.archived.push(archived_space),
        }
        Ok((closed, i))
    }

    /// Restores an archived space to active browsing and switches to it.
    pub fn restore_archived_space(&mut self, id: ArchiveId) -> Result<SpaceId, Refused> {
        self.restore_archived_space_at(id, None, true)
    }

    /// Restores an archived space at `insert_at` (clamped before any private space, or appended
    /// before private when `None`). Switches `active_space` to it iff `switch` is true.
    pub fn restore_archived_space_at(
        &mut self,
        id: ArchiveId,
        insert_at: Option<usize>,
        switch: bool,
    ) -> Result<SpaceId, Refused> {
        let pos = self.archived.iter().position(|a| a.id == id).ok_or(Refused::NoSuchArchive)?;
        let arch = self.archived.remove(pos);

        let sid = SpaceId(self.fresh());
        let normal_end = self.spaces.iter().position(|s| s.private).unwrap_or(self.spaces.len());
        let at = insert_at.map(|i| i.min(normal_end)).unwrap_or(normal_end);
        self.spaces.insert(
            at,
            Space {
                id: sid,
                name: arch.name,
                hue: arch.hue,
                color: arch.color.filter(|c| crate::theme::parse_hex(c).is_some()),
                pinned: vec![],
                kept: vec![],
                folders: vec![],
                tabs: vec![],
                active: None,
                private: false,
                splits: vec![],
                jar: arch.jar,
            },
        );

        let mut order: Vec<TabId> = Vec::new();
        let add_tab = |b: &mut Browser, at: &ArchivedTab, preserved: bool| -> TabId {
            let tid = TabId(b.fresh());
            let saved_url = if preserved { at.saved_url.clone().or_else(|| Some(at.url.clone())) } else { None };
            let saved_title = if preserved {
                at.saved_title
                    .clone()
                    .or_else(|| (!at.title.trim().is_empty()).then(|| at.title.clone()))
            } else {
                None
            };
            b.tabs.insert(
                tid,
                Tab {
                    id: tid,
                    space: sid,
                    url: at.url.clone(),
                    title: at.title.clone(),
                    loading: false,
                    last_active: 0,
                    open: if preserved { at.open } else { true },
                    saved_url,
                    saved_title,
                },
            );
            tid
        };

        let mut pinned_ids = Vec::with_capacity(arch.pinned.len());
        for t in &arch.pinned {
            let tid = add_tab(self, t, true);
            pinned_ids.push(tid);
            order.push(tid);
        }
        let mut kept_ids = Vec::with_capacity(arch.kept.len());
        for t in &arch.kept {
            let tid = add_tab(self, t, true);
            kept_ids.push(tid);
            order.push(tid);
        }

        let mut restored_folders = Vec::new();
        let mut seen_names = std::collections::BTreeSet::new();
        let mut orphan_regular_ids = Vec::new();
        for section in [Section::Kept, Section::Regular] {
            for af in arch.folders.iter().filter(|f| f.section == section) {
                let preserved = section == Section::Kept;
                let mut f_tabs = Vec::with_capacity(af.tabs.len());
                for t in &af.tabs {
                    let tid = add_tab(self, t, preserved);
                    f_tabs.push(tid);
                    order.push(tid);
                }
                let clean: String = af.name.trim().chars().take(MAX_FOLDER_NAME).collect();
                if !clean.is_empty() && seen_names.insert(clean.to_ascii_lowercase()) {
                    let fid = FolderId(self.fresh());
                    restored_folders.push(Folder {
                        id: fid,
                        name: clean,
                        section,
                        open: af.open,
                        tabs: f_tabs,
                    });
                } else if preserved {
                    kept_ids.extend(f_tabs);
                } else {
                    orphan_regular_ids.extend(f_tabs);
                }
            }
        }

        let mut regular_ids = orphan_regular_ids;
        for t in &arch.tabs {
            let tid = add_tab(self, t, false);
            regular_ids.push(tid);
            order.push(tid);
        }

        let active_candidate = arch
            .active
            .and_then(|i| order.get(i).copied())
            .filter(|tid| self.tab(*tid).is_some_and(|t| t.open));

        let valid_splits: Vec<Split> = {
            let mut seen = std::collections::BTreeSet::new();
            arch.splits
                .iter()
                .filter_map(|spl| {
                    let (&a, &b_id) = (order.get(spl.a)?, order.get(spl.b)?);
                    if a == b_id
                        || !self.tab(a).is_some_and(|t| t.open)
                        || !self.tab(b_id).is_some_and(|t| t.open)
                        || !seen.insert(a)
                        || !seen.insert(b_id)
                    {
                        return None;
                    }
                    let share = if spl.share == 0 { Split::EVEN } else { spl.share.clamp(Split::MIN, Split::MAX) };
                    Some(Split { a, b: b_id, axis: spl.axis, share })
                })
                .collect()
        };

        if let Some(a) = active_candidate {
            let now = self.tick();
            if let Some(t) = self.tabs.get_mut(&a) {
                t.last_active = now;
            }
        }

        let sp = self.space_mut(sid).expect("inserted above");
        sp.pinned = pinned_ids;
        sp.kept = kept_ids;
        sp.folders = restored_folders;
        sp.tabs = regular_ids;
        sp.active = active_candidate;
        sp.splits = valid_splits;

        if switch {
            self.active_space = sid;
        }
        Ok(sid)
    }

    /// Permanently removes an archived space without touching browsing history.
    pub fn delete_archived_space(&mut self, id: ArchiveId) -> Result<ArchivedSpace, Refused> {
        let pos = self.archived.iter().position(|a| a.id == id).ok_or(Refused::NoSuchArchive)?;
        Ok(self.archived.remove(pos))
    }
}
