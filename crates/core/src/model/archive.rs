use super::*;
use crate::shelf::ShelfId;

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
    pub color: Option<SpaceColor>,
    pub owner: Option<FolderOwner>,
    pub task: Option<Box<crate::agent_task::Task>>,
}

/// One folder let go on its own, out of a space that stays: it waits on the shelf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchivedFolderEntry {
    pub id: ArchiveId,
    /// The space it came from, restored into when it still exists.
    pub space: SpaceId,
    /// That space's name when the folder left it, for the archive's list.
    pub space_name: String,
    pub folder: ArchivedFolder,
    pub archived_at: u64,
    /// Where it sat among its space's folders, so a restore puts it back there.
    pub position: usize,
    /// When its time on the shelf began (unix seconds; [`Browser::past_their_time`]). 0 until the
    /// first check, for one an older build saved ([`Browser::start_shelf_time`]).
    pub since: u64,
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
    /// When its time on the shelf began, as [`ArchivedFolderEntry::since`].
    pub since: u64,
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
        let taken = arch.id.0 == 0 || self.archived.iter().any(|a| a.id == arch.id) || self.archived_folders.iter().any(|a| a.id == arch.id);
        if taken {
            arch.id = ArchiveId(self.fresh());
        } else if arch.id.0 >= self.next_id {
            self.next_id = arch.id.0 + 1;
        }
        self.archived.push(arch);
    }

    /// Appends a folder archive read from a save, keeping its id when free (as
    /// `push_restored_archive`).
    pub(crate) fn push_restored_folder_archive(&mut self, mut entry: ArchivedFolderEntry) {
        let taken = entry.id.0 == 0 || self.archived.iter().any(|a| a.id == entry.id) || self.archived_folders.iter().any(|a| a.id == entry.id);
        if taken {
            entry.id = ArchiveId(self.fresh());
        } else if entry.id.0 >= self.next_id {
            self.next_id = entry.id.0 + 1;
        }
        self.archived_folders.push(entry);
    }

    pub(super) fn snapshot_archived_folder(&self, f: &Folder) -> ArchivedFolder {
        ArchivedFolder {
            name: f.name.clone(),
            section: f.section,
            open: f.open,
            tabs: f.tabs.iter().map(|&tid| self.snapshot_archived_tab(tid, f.section == Section::Kept)).collect(),
            color: f.color.clone(),
            owner: handed_back(&f.owner),
            task: ended_task(f),
        }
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
        self.check_archivable(id)?;
        let aid = ArchiveId(self.fresh());
        let (closed, orig_idx) = self.archive_space_inner(id, aid, archived_at, None);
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
        self.check_archivable(id)?;
        let aid = if archive_id.0 == 0 || self.archived.iter().any(|a| a.id == archive_id) {
            ArchiveId(self.fresh())
        } else {
            if archive_id.0 >= self.next_id {
                self.next_id = archive_id.0 + 1;
            }
            archive_id
        };
        let (closed, _) = self.archive_space_inner(id, aid, archived_at, insert_archive_at);
        Ok(closed)
    }

    /// Whether `id` may be archived. Asked before an archive takes an id, so a refusal changes nothing.
    fn check_archivable(&self, id: SpaceId) -> Result<(), Refused> {
        if self.space(id).ok_or(Refused::NoSuchSpace)?.private {
            return Err(Refused::AcrossPrivate);
        }
        if !self.can_archive_normal() {
            return Err(Refused::LastSpace);
        }
        Ok(())
    }

    /// Archives `id`, which [`Browser::check_archivable`] allowed.
    fn archive_space_inner(
        &mut self,
        id: SpaceId,
        aid: ArchiveId,
        archived_at: u64,
        insert_archive_at: Option<usize>,
    ) -> (Vec<TabId>, usize) {
        // One an Undo puts back starts its time again: it was just in use.
        let since = self.shelf_since(archived_at);
        let sp = self.space(id).expect("checked");
        let folders = sp
            .folders_in(Section::Kept)
            .chain(sp.folders_in(Section::Regular))
            .map(|f| {
                let mut saved = self.snapshot_archived_folder(f);
                if let Some(task) = &mut saved.task {
                    task.archived_position = task.conversation.take().and_then(|tab| sp.ordered().position(|id| id == tab));
                }
                saved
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
            since,
            jar: sp.jar,
        };
        // Folders let go from it before find it again by name when it comes back.
        for a in self.archived_folders.iter_mut().filter(|a| a.space == id) {
            a.space_name = archived_space.name.clone();
        }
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
        (closed, i)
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
                        color: af.color.clone(),
                        owner: handed_back(&af.owner),
                        task: af.task.clone(),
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

        for f in &mut restored_folders {
            if let Some(task) = &mut f.task {
                task.conversation = task.archived_position.take().and_then(|i| order.get(i).copied())
                    .filter(|&id| self.tab(id).is_some_and(|t| t.url == "lointain://agent"));
            }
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

        // The folders let go from it before it was: they belong to it again.
        let name = self.space(sid).expect("inserted above").name.clone();
        let here: Vec<SpaceId> = self.spaces.iter().map(|s| s.id).collect();
        for a in self.archived_folders.iter_mut().filter(|a| !here.contains(&a.space) && a.space_name == name) {
            a.space = sid;
        }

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

    // ---- Letting one folder go -------------------------------------------------------------------

    /// Archives folder `fid` of `space` on its own: its tabs leave the space and the folder (name,
    /// section, colour, owner, every tab's address and kept origin) waits in `archived_folders`.
    /// A split with one of its tabs ends; the active tab moves on as when it closes. Refused
    /// (`AcrossPrivate`) in the private space, whose pages are never kept.
    /// Returns the archive's id and the tabs that left.
    pub fn archive_folder(&mut self, space: SpaceId, fid: FolderId, archived_at: u64) -> Result<(ArchiveId, Vec<TabId>), Refused> {
        let sp = self.space(space).ok_or(Refused::NoSuchSpace)?;
        if sp.private {
            return Err(Refused::AcrossPrivate);
        }
        let f = sp.folder(fid).ok_or(Refused::NoSuchFolder)?;
        let folder = self.snapshot_archived_folder(f);
        let space_name = sp.name.clone();
        let position = sp.folders.iter().position(|x| x.id == fid).unwrap_or(0);
        let removed = self.remove_folder_and_tabs(space, fid)?;
        let id = ArchiveId(self.fresh());
        let since = self.shelf_since(archived_at);
        self.archived_folders.push(ArchivedFolderEntry { id, space, space_name, folder, archived_at, position, since });
        Ok((id, removed))
    }

    // ---- How long the shelf keeps things ---------------------------------------------------------

    /// When the time of something let go at `at` begins. Never before the latest time this browser
    /// has seen: a clock set back when it was let go, then put right, must not age it.
    fn shelf_since(&mut self, at: u64) -> u64 {
        self.saw_time(at);
        self.shelf_clock
    }

    /// It is `now`, or later than any time seen before: a clock set back is not believed.
    pub fn saw_time(&mut self, now: u64) {
        self.shelf_clock = self.shelf_clock.max(now);
    }

    /// The latest time the shelf has seen, for the saved session.
    pub fn shelf_clock(&self) -> u64 {
        self.shelf_clock
    }

    pub(crate) fn set_shelf_clock(&mut self, at: u64) {
        let known = self.archived.iter().map(|a| a.since).chain(self.archived_folders.iter().map(|a| a.since)).max().unwrap_or(0);
        self.shelf_clock = at.max(known);
    }

    /// Starts the time of what has none: archived by an older build, which promised to keep it, so
    /// it counts from now and never from the day it was archived. True when something started (it
    /// is to be saved, so it starts only once).
    pub fn start_shelf_time(&mut self, now: u64) -> bool {
        let now = self.shelf_since(now);
        let mut started = false;
        for since in self.archived.iter_mut().map(|a| &mut a.since).chain(self.archived_folders.iter_mut().map(|a| &mut a.since)) {
            if *since == 0 {
                *since = now;
                started = true;
            }
        }
        started
    }

    /// The folders and Spaces on the shelf for `days` whole days or more (0: none, ever). A clock
    /// set back ages nothing.
    pub fn past_their_time(&self, days: u32, now: u64) -> Vec<ShelfId> {
        if days == 0 {
            return vec![];
        }
        let kept = u64::from(days) * 86_400;
        let past = |since: u64| since > 0 && now.saturating_sub(since) >= kept;
        let folders = self.archived_folders.iter().filter(|a| past(a.since)).map(|a| ShelfId::Folder(a.id));
        folders.chain(self.archived.iter().filter(|a| past(a.since)).map(|a| ShelfId::Space(a.id))).collect()
    }

    /// Puts an archived folder back: into the space it came from when that space is still here
    /// (and not private), else into `fallback`. Its tabs come back with fresh ids, regular ones
    /// open, kept ones as they were; a name taken meanwhile gets a number. Returns the space, the
    /// new folder and its tabs.
    pub fn restore_archived_folder(&mut self, id: ArchiveId, fallback: SpaceId) -> Result<(SpaceId, FolderId, Vec<TabId>), Refused> {
        let pos = self.archived_folders.iter().position(|a| a.id == id).ok_or(Refused::NoSuchArchive)?;
        let origin = self.archived_folders[pos].space;
        let into = if self.space(origin).is_some_and(|s| !s.private) {
            origin
        } else if self.space(fallback).is_some_and(|s| !s.private) {
            fallback
        } else {
            return Err(Refused::AcrossPrivate);
        };
        let entry = self.archived_folders.remove(pos);
        // Back where it was in its own space; at the end of another.
        let at = (into == origin).then_some(entry.position);
        let (fid, tabs) = self.insert_folder_copy_at(into, &entry.folder, at);
        Ok((into, fid, tabs))
    }

    /// Permanently forgets an archived folder.
    pub fn delete_archived_folder(&mut self, id: ArchiveId) -> Result<ArchivedFolderEntry, Refused> {
        let pos = self.archived_folders.iter().position(|a| a.id == id).ok_or(Refused::NoSuchArchive)?;
        Ok(self.archived_folders.remove(pos))
    }

    /// Builds a folder in `space` from `af` (fresh tab and folder ids, a free name), placed after
    /// folder `after` in its section, else last. Returns the folder and its tabs in order.
    pub(crate) fn insert_folder_copy(&mut self, space: SpaceId, af: &ArchivedFolder, after: Option<FolderId>) -> (FolderId, Vec<TabId>) {
        let at = after.and_then(|a| self.space(space).and_then(|s| s.folders.iter().position(|f| f.id == a))).map(|i| i + 1);
        self.insert_folder_copy_at(space, af, at)
    }

    /// As `insert_folder_copy`, at index `at` among the space's folders (clamped), else last.
    pub(super) fn insert_folder_copy_at(&mut self, space: SpaceId, af: &ArchivedFolder, at: Option<usize>) -> (FolderId, Vec<TabId>) {
        let preserved = af.section == Section::Kept;
        let mut ids = Vec::with_capacity(af.tabs.len());
        for at in &af.tabs {
            let tid = TabId(self.fresh());
            let saved_url = preserved.then(|| at.saved_url.clone().unwrap_or_else(|| at.url.clone()));
            let saved_title = if preserved {
                at.saved_title.clone().or_else(|| (!at.title.trim().is_empty()).then(|| at.title.clone()))
            } else {
                None
            };
            self.tabs.insert(
                tid,
                Tab {
                    id: tid,
                    space,
                    url: at.url.clone(),
                    title: at.title.clone(),
                    loading: false,
                    last_active: 0,
                    open: if preserved { at.open } else { true },
                    saved_url,
                    saved_title,
                },
            );
            ids.push(tid);
        }
        let fid = FolderId(self.fresh());
        let s = self.space_mut(space).expect("caller checked the space");
        let base: String = af.name.trim().chars().take(MAX_FOLDER_NAME).collect();
        let base = if base.is_empty() { "Folder".to_string() } else { base };
        let name = Self::unique_folder_name(s, &base);
        let folder = Folder { id: fid, name, section: af.section, open: af.open, tabs: ids.clone(), color: af.color.clone(), owner: handed_back(&af.owner), task: af.task.clone() };
        let at = at.map_or(s.folders.len(), |i| i.min(s.folders.len()));
        s.folders.insert(at, folder);
        (fid, ids)
    }
}

/// An agent's folder that comes back from an archive or an Undo comes back handed back: its run
/// (and the run's token, which reaches only the folder's old id) ended when it went away, so it
/// waits for the person rather than showing a run with no agent behind it.
fn handed_back(owner: &Option<FolderOwner>) -> Option<FolderOwner> {
    owner.as_ref().map(|o| FolderOwner { agent: o.agent.clone(), done: true, result: o.result.clone() })
}

/// `f`'s task as it stands once the folder has left: a run still going was stopped by that.
fn ended_task(f: &Folder) -> Option<Box<crate::agent_task::Task>> {
    let mut copy = f.clone();
    super::folders::stop_task(&mut copy);
    copy.task
}
