use super::*;

impl Browser {
    fn normalize_folder_name(name: &str) -> Result<String, Refused> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(Refused::EmptyFolderName);
        }
        Ok(trimmed.chars().take(MAX_FOLDER_NAME).collect())
    }

    fn folder_name_taken(s: &Space, name: &str, ignore: Option<FolderId>) -> bool {
        s.folders
            .iter()
            .any(|f| Some(f.id) != ignore && f.name.eq_ignore_ascii_case(name))
    }

    fn unique_folder_name(s: &Space, base: &str) -> String {
        if !Self::folder_name_taken(s, base, None) {
            return base.to_string();
        }
        for n in 2..=999 {
            let suffix = format!(" ({n})");
            let max_base = MAX_FOLDER_NAME.saturating_sub(suffix.chars().count());
            let prefix: String = base.chars().take(max_base).collect();
            let candidate = format!("{prefix}{suffix}");
            if !Self::folder_name_taken(s, &candidate, None) {
                return candidate;
            }
        }
        base.to_string()
    }

    // ---- single-level folders ---------------------------------------------------------------

    /// Creates a new single-level folder in `space` under `section`, optionally moving
    /// `initial_tabs` into it (converting their preserved/regular type to match `section`).
    pub fn create_folder(&mut self, space: SpaceId, name: &str, section: Section, initial_tabs: &[TabId]) -> Result<FolderId, Refused> {
        let clean = Self::normalize_folder_name(name)?;
        {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            if Self::folder_name_taken(s, &clean, None) {
                return Err(Refused::DuplicateFolderName);
            }
            let mut seen = std::collections::BTreeSet::new();
            for &tid in initial_tabs {
                if !seen.insert(tid) {
                    return Err(Refused::SameTab);
                }
                let t = self.tabs.get(&tid).ok_or(Refused::NoSuchTab)?;
                if t.space != space {
                    return Err(Refused::OtherSpace);
                }
            }
        }
        let fid = FolderId(self.fresh());
        self.space_mut(space).expect("checked").folders.push(Folder {
            id: fid,
            name: clean,
            section,
            open: true,
            tabs: vec![],
        });
        for (idx, &tid) in initial_tabs.iter().enumerate() {
            self.place_tab_at(tid, space, Placement::Folder(fid), idx)?;
        }
        Ok(fid)
    }

    pub fn rename_folder(&mut self, space: SpaceId, fid: FolderId, name: &str) -> Result<(), Refused> {
        let clean = Self::normalize_folder_name(name)?;
        let s = self.space_mut(space).ok_or(Refused::NoSuchSpace)?;
        if s.folder(fid).is_none() {
            return Err(Refused::NoSuchFolder);
        }
        if Self::folder_name_taken(s, &clean, Some(fid)) {
            return Err(Refused::DuplicateFolderName);
        }
        s.folder_mut(fid).expect("checked").name = clean;
        Ok(())
    }

    pub fn set_folder_open(&mut self, space: SpaceId, fid: FolderId, open: bool) -> Result<(), Refused> {
        let s = self.space_mut(space).ok_or(Refused::NoSuchSpace)?;
        let f = s.folder_mut(fid).ok_or(Refused::NoSuchFolder)?;
        f.open = open;
        Ok(())
    }

    pub fn toggle_folder(&mut self, space: SpaceId, fid: FolderId) -> Result<bool, Refused> {
        let s = self.space_mut(space).ok_or(Refused::NoSuchSpace)?;
        let f = s.folder_mut(fid).ok_or(Refused::NoSuchFolder)?;
        f.open = !f.open;
        Ok(f.open)
    }

    /// Converts a folder between `Section::Kept` and `Section::Regular`, converting all members.
    pub fn convert_folder(&mut self, space: SpaceId, fid: FolderId, section: Section) -> Result<(), Refused> {
        let members = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            let f = s.folder(fid).ok_or(Refused::NoSuchFolder)?;
            if f.section == section {
                return Ok(());
            }
            f.tabs.clone()
        };
        let preserved = section == Section::Kept;
        for tid in members {
            if let Some(t) = self.tabs.get_mut(&tid) {
                Self::apply_tab_kind(t, preserved);
            }
        }
        let s = self.space_mut(space).expect("checked");
        s.folder_mut(fid).expect("checked").section = section;
        Ok(())
    }

    /// Reorders `fid` to `section_index` among folders of `target_section` in `space`, converting
    /// its section and all members if `target_section` differs.
    pub fn place_folder(&mut self, space: SpaceId, fid: FolderId, target_section: Section, section_index: usize) -> Result<(), Refused> {
        let other_count = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            if s.folder(fid).is_none() {
                return Err(Refused::NoSuchFolder);
            }
            s.folders.iter().filter(|f| f.id != fid && f.section == target_section).count()
        };
        if section_index > other_count {
            return Err(Refused::IndexOutOfRange);
        }
        self.convert_folder(space, fid, target_section)?;
        let s = self.space_mut(space).expect("checked");
        let pos = s.folders.iter().position(|f| f.id == fid).expect("checked");
        let folder = s.folders.remove(pos);
        // Find insertion index in `s.folders` corresponding to `section_index` within `target_section`.
        let mut seen = 0usize;
        let mut insert_at = s.folders.len();
        for (i, f) in s.folders.iter().enumerate() {
            if f.section == target_section {
                if seen == section_index {
                    insert_at = i;
                    break;
                }
                seen += 1;
            }
        }
        s.folders.insert(insert_at, folder);
        Ok(())
    }

    /// Moves a whole folder and all its member tabs to `dst_space`, retaining its section
    /// (`Kept` stays `Kept`, `Regular` stays `Regular` — never auto-keeps).
    pub fn move_folder_to_space(&mut self, fid: FolderId, dst_space: SpaceId) -> Result<(), Refused> {
        let from = self
            .spaces
            .iter()
            .find(|s| s.folder(fid).is_some())
            .map(|s| s.id)
            .ok_or(Refused::NoSuchFolder)?;
        let dst_private = self.space(dst_space).ok_or(Refused::NoSuchSpace)?.private;
        if dst_private != self.space(from).expect("checked").private {
            return Err(Refused::AcrossPrivate);
        }
        if from == dst_space {
            return Ok(());
        }
        let mut folder = {
            let src = self.space_mut(from).expect("checked");
            let pos = src.folders.iter().position(|f| f.id == fid).expect("checked");
            src.folders.remove(pos)
        };
        let moved_active = {
            let src = self.space_mut(from).expect("checked");
            let was_active = src.active.is_some_and(|a| folder.tabs.contains(&a));
            src.splits.retain(|sp| !folder.tabs.contains(&sp.a) && !folder.tabs.contains(&sp.b));
            was_active
        };
        for &tid in &folder.tabs {
            if let Some(t) = self.tabs.get_mut(&tid) {
                t.space = dst_space;
            }
        }
        if moved_active {
            let next = self.fallback_active(from, None, None);
            self.space_mut(from).expect("checked").active = next;
            if let Some(next) = next {
                let now = self.tick();
                if let Some(t) = self.tabs.get_mut(&next) {
                    t.last_active = now;
                }
            }
        }
        let first_open = folder.tabs.iter().copied().find(|&tid| self.is_tab_open(tid));
        let dst = self.space_mut(dst_space).expect("checked");
        folder.name = Self::unique_folder_name(dst, &folder.name);
        dst.folders.push(folder);
        if dst.active.is_none()
            && let Some(open_id) = first_open
        {
            dst.active = Some(open_id);
        }
        Ok(())
    }

    /// Removes the folder container only, keeping all its members loose in the same section.
    pub fn dissolve_folder(&mut self, space: SpaceId, fid: FolderId) -> Result<(), Refused> {
        let s = self.space_mut(space).ok_or(Refused::NoSuchSpace)?;
        let pos = s.folders.iter().position(|f| f.id == fid).ok_or(Refused::NoSuchFolder)?;
        let folder = s.folders.remove(pos);
        match folder.section {
            Section::Kept => s.kept.extend(folder.tabs),
            Section::Regular => s.tabs.extend(folder.tabs),
        }
        Ok(())
    }

    /// Opens all tabs inside a kept folder, expands it, and selects its first tab.
    pub fn open_all_in_folder(&mut self, space: SpaceId, fid: FolderId) -> Result<Vec<TabId>, Refused> {
        let members = {
            let s = self.space_mut(space).ok_or(Refused::NoSuchSpace)?;
            let f = s.folder_mut(fid).ok_or(Refused::NoSuchFolder)?;
            f.open = true;
            f.tabs.clone()
        };
        for &tid in &members {
            if let Some(t) = self.tabs.get_mut(&tid) {
                t.open = true;
            }
        }
        if let Some(&first) = members.first() {
            let now = self.tick();
            if let Some(t) = self.tabs.get_mut(&first) {
                t.last_active = now;
            }
            self.space_mut(space).expect("checked").active = Some(first);
            self.active_space = space;
        }
        Ok(members)
    }

    /// Closes running pages for all open tabs in a kept folder, leaving muted links behind.
    /// Returns the `TabId`s whose running pages closed.
    pub fn close_all_keeping_links(&mut self, space: SpaceId, fid: FolderId) -> Result<Vec<TabId>, Refused> {
        let members = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            let f = s.folder(fid).ok_or(Refused::NoSuchFolder)?;
            if f.section != Section::Kept {
                return Err(Refused::NotPreserved);
            }
            f.tabs.clone()
        };
        let mut closed = vec![];
        let mut active_closed = false;
        {
            let tabs = &self.tabs;
            let s = self.spaces.iter_mut().find(|s| s.id == space).expect("checked");
            for &tid in &members {
                if tabs.get(&tid).is_some_and(|t| t.open) {
                    if s.active == Some(tid) {
                        active_closed = true;
                    }
                    s.splits.retain(|sp| !sp.has(tid));
                    closed.push(tid);
                }
            }
        }
        for &tid in &closed {
            if let Some(t) = self.tabs.get_mut(&tid) {
                t.open = false;
                t.loading = false;
                if let Some(orig) = t.saved_url.clone() {
                    t.url = orig;
                }
                if let Some(st) = t.saved_title.clone() {
                    t.title = st;
                }
            }
        }
        if active_closed {
            let next = self.fallback_active(space, None, None);
            self.space_mut(space).expect("checked").active = next;
            if let Some(next) = next {
                let now = self.tick();
                if let Some(t) = self.tabs.get_mut(&next) {
                    t.last_active = now;
                }
            }
        }
        Ok(closed)
    }

    /// Removes all member tabs inside a regular folder, leaving the empty folder behind.
    /// Returns the removed `TabId`s.
    pub fn close_all_regular_in_folder(&mut self, space: SpaceId, fid: FolderId) -> Result<Vec<TabId>, Refused> {
        let members = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            let f = s.folder(fid).ok_or(Refused::NoSuchFolder)?;
            if f.section != Section::Regular {
                return Err(Refused::AlreadyKept);
            }
            f.tabs.clone()
        };
        let mut active_closed = false;
        {
            let s = self.space_mut(space).expect("checked");
            let f = s.folder_mut(fid).expect("checked");
            f.tabs.clear();
            for &tid in &members {
                if s.active == Some(tid) {
                    active_closed = true;
                }
                s.splits.retain(|sp| !sp.has(tid));
            }
        }
        for &tid in &members {
            self.tabs.remove(&tid);
        }
        if active_closed {
            let next = self.fallback_active(space, None, None);
            self.space_mut(space).expect("checked").active = next;
            if let Some(next) = next {
                let now = self.tick();
                if let Some(t) = self.tabs.get_mut(&next) {
                    t.last_active = now;
                }
            }
        }
        Ok(members)
    }
}
