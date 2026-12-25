use super::*;

/// A name as drawn in the sidebar: control characters (newlines, bells) and bidi overrides,
/// which could make a name read as something else, are dropped.
fn without_controls(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).collect()
}

/// `name` as a person would read it: lower case, the Cyrillic and Greek letters that pass for
/// Latin ones folded onto them, everything but letters and digits dropped.
fn looks_like(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| match c {
            'а' | 'α' | 'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'і' | 'ι' | 'ı' | 'í' | 'ì' | 'î' | 'ï' | '1' => 'i',
            'о' | 'ο' | 'ó' | 'ò' | 'ô' | 'ö' | 'õ' | '0' => 'o',
            'ń' | 'ñ' => 'n',
            'т' | 'τ' => 't',
            'п' | 'ո' => 'n',
            'ӏ' => 'l',
            '\u{ff41}'..='\u{ff5a}' => char::from_u32(c as u32 - 0xff41 + u32::from('a')).unwrap_or(c),
            c => c,
        })
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// An agent's name as a folder keeps it. A run cannot call itself Lointain or "you": the lines
/// its name opens would read as the browser's or the person's.
pub(crate) fn agent_name(raw: &str) -> String {
    let agent = crate::agent_row::agent_text(&without_controls(raw), MAX_AGENT_NAME);
    let ours = looks_like(&agent).contains("lointain") || ["you", "answered"].iter().any(|w| agent.eq_ignore_ascii_case(w));
    if agent.is_empty() || ours { "agent".to_string() } else { agent }
}

impl Browser {
    fn normalize_folder_name(name: &str) -> Result<String, Refused> {
        let clean = without_controls(name);
        let trimmed = clean.trim();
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

    pub(super) fn unique_folder_name(s: &Space, base: &str) -> String {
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
            color: None,
            owner: None,
            task: None,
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
        let f = s.folder_mut(fid).expect("checked");
        f.section = section;
        // Keeping a folder makes it the person's: an agent's run over it ends there.
        if preserved {
            stop_task(f);
            f.owner = None;
        }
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
        // Right after the one it follows in the sidebar, or before the first.
        let order: Vec<FolderId> = s.folders_in(target_section).map(|f| f.id).collect();
        let at = |fid: FolderId| s.folders.iter().position(|f| f.id == fid).expect("in this Space");
        let insert_at = match section_index.checked_sub(1) {
            Some(before) => at(order[before]) + 1,
            None => order.first().map_or(s.folders.len(), |&first| at(first)),
        };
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

    // ---- Whole-folder steps: find, colour, owner, remove, duplicate, split --------------------

    /// The space holding folder `fid`, if any.
    pub fn folder_space(&self, fid: FolderId) -> Option<SpaceId> {
        self.spaces.iter().find(|s| s.folder(fid).is_some()).map(|s| s.id)
    }

    /// The folder holding the current space's active tab, if any.
    pub fn active_folder(&self) -> Option<&Folder> {
        let sp = self.current();
        sp.active.and_then(|a| sp.folder_of(a))
    }

    /// Gives folder `fid` a colour of its own (a palette index, or `#rgb` / `#rrggbb`), or takes
    /// it back to its space's colour with `None`. Refused (`BadColor`) for anything else.
    pub fn set_folder_color(&mut self, space: SpaceId, fid: FolderId, color: Option<SpaceColor>) -> Result<(), Refused> {
        if let Some(SpaceColor::Own(hex)) = &color
            && !(hex.starts_with('#') && matches!(hex.len(), 4 | 7) && crate::theme::parse_hex(hex).is_some())
        {
            return Err(Refused::BadColor);
        }
        let s = self.space_mut(space).ok_or(Refused::NoSuchSpace)?;
        s.folder_mut(fid).ok_or(Refused::NoSuchFolder)?.color = color;
        Ok(())
    }

    /// Creates a Regular folder in `space` owned by agent `agent`, for one agent run. The name is
    /// made free (`Research (2)`) rather than refused, since an agent cannot pick another.
    pub fn create_agent_folder(&mut self, space: SpaceId, name: &str, agent: &str) -> Result<FolderId, Refused> {
        let clean = Self::normalize_folder_name(name)?;
        let agent = agent_name(agent);
        let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
        let free = Self::unique_folder_name(s, &clean);
        let fid = self.create_folder(space, &free, Section::Regular, &[])?;
        self.space_mut(space).expect("checked").folder_mut(fid).expect("made").owner = Some(FolderOwner { agent, done: false, result: None });
        Ok(fid)
    }

    /// The agent hands its folder back: the run is over, and the folder waits for the person to
    /// keep it or let it go. Refused (`NotOwned`) on a folder no agent owns.
    pub fn hand_back_folder(&mut self, space: SpaceId, fid: FolderId) -> Result<(), Refused> {
        let s = self.space_mut(space).ok_or(Refused::NoSuchSpace)?;
        let f = s.folder_mut(fid).ok_or(Refused::NoSuchFolder)?;
        let owner = f.owner.as_mut().ok_or(Refused::NotOwned)?;
        owner.done = true;
        Ok(())
    }

    /// The task kept with folder `fid`, wherever it is.
    pub fn task_mut(&mut self, fid: FolderId) -> Option<&mut crate::agent_task::Task> {
        let space = self.folder_space(fid)?;
        self.space_mut(space)?.folder_mut(fid)?.task.as_deref_mut()
    }

    /// Puts `task` on folder `fid`.
    pub fn set_task(&mut self, fid: FolderId, task: crate::agent_task::Task) -> Result<(), Refused> {
        let space = self.folder_space(fid).ok_or(Refused::NoSuchFolder)?;
        self.space_mut(space).and_then(|s| s.folder_mut(fid)).ok_or(Refused::NoSuchFolder)?.task = Some(Box::new(task));
        Ok(())
    }

    /// Sets a handed-back task's folder going again, without its old answer. Returns the words
    /// to hand over; `None` for a folder whose run is still going or that has no task.
    pub fn restart_task(&mut self, fid: FolderId) -> Option<String> {
        let space = self.folder_space(fid)?;
        let f = self.space_mut(space)?.folder_mut(fid)?;
        let owner = f.owner.as_mut().filter(|o| o.done)?;
        let task = f.task.as_mut()?;
        let was = std::mem::take(&mut **task);
        **task = crate::agent_task::Task { turns: was.turns, added: was.added, ..crate::agent_task::Task::new(&was.words) };
        owner.done = false;
        owner.result = None;
        Some(task.request())
    }

    /// Earlier builds kept a task's conversation in a tab of its own. Its folder has the answer
    /// now, so such a tab in a save goes, wherever it was moved to.
    pub fn drop_agent_tabs(&mut self) {
        let old: Vec<TabId> = self.tabs.values().filter(|t| t.url == "lointain://agent").map(|t| t.id).collect();
        for id in old {
            let _ = self.close_tab(id);
            // A kept or pinned one is still a row.
            if self.tabs.remove(&id).is_some() {
                for s in &mut self.spaces {
                    s.pinned.retain(|t| *t != id);
                    s.kept.retain(|t| *t != id);
                    s.tabs.retain(|t| *t != id);
                    for f in &mut s.folders {
                        f.tabs.retain(|t| *t != id);
                    }
                }
            }
        }
    }

    /// Asks the finished task of folder `fid` something more: what was asked and answered becomes a
    /// turn, and `words` the request. `None` for a folder whose run is still going.
    pub fn follow_task(&mut self, fid: FolderId, words: &str) -> Option<()> {
        let space = self.folder_space(fid)?;
        let f = self.space_mut(space)?.folder_mut(fid)?;
        let owner = f.owner.get_or_insert_with(|| FolderOwner { agent: crate::claude_code::NAME.into(), done: true, result: None });
        if !owner.done {
            return None;
        }
        let task = f.task.as_mut()?;
        let was = std::mem::take(&mut **task);
        let mut turns = was.turns.clone();
        if let Some(answer) = was.answer.clone().or(was.sentence.clone()) {
            turns.push((was.request(), answer));
        }
        **task = crate::agent_task::Task { turns, ..crate::agent_task::Task::new(words) };
        owner.done = false;
        owner.result = None;
        Some(())
    }

    /// The task of a folder whose run is about to be taken away was stopped by that.
    pub fn stop_running_task(&mut self, fid: FolderId) {
        if let Some(space) = self.folder_space(fid)
            && let Some(f) = self.space_mut(space).and_then(|s| s.folder_mut(fid))
        {
            stop_task(f);
        }
    }

    /// The sentence a handed-back run leaves on its folder, cleaned as any agent's words are;
    /// nothing for an empty one. Refused (`NotOwned`) on a folder no agent owns.
    pub fn set_folder_result(&mut self, space: SpaceId, fid: FolderId, words: &str) -> Result<(), Refused> {
        let s = self.space_mut(space).ok_or(Refused::NoSuchSpace)?;
        let f = s.folder_mut(fid).ok_or(Refused::NoSuchFolder)?;
        let owner = f.owner.as_mut().ok_or(Refused::NotOwned)?;
        let words = crate::agent_row::agent_text(words, crate::agent_row::MAX_RESULT);
        owner.result = (!words.is_empty()).then_some(words);
        Ok(())
    }

    /// Opens a new tab at `url` at the end of folder `fid` (a Regular folder's tab is live; a Kept
    /// folder's is a kept link, open). Does not select it.
    pub fn new_tab_in_folder(&mut self, space: SpaceId, fid: FolderId, url: &str) -> Result<TabId, Refused> {
        let end = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            s.folder(fid).ok_or(Refused::NoSuchFolder)?.tabs.len()
        };
        let tid = TabId(self.fresh());
        self.tabs.insert(
            tid,
            Tab { id: tid, space, url: url.into(), title: String::new(), loading: true, last_active: 0, open: true, saved_url: None, saved_title: None },
        );
        self.space_mut(space).expect("checked").tabs.push(tid);
        if let Err(e) = self.place_tab_at(tid, space, Placement::Folder(fid), end) {
            let s = self.space_mut(space).expect("checked");
            s.tabs.retain(|&t| t != tid);
            self.tabs.remove(&tid);
            return Err(e);
        }
        Ok(tid)
    }

    /// Removes folder `fid` and every tab in it, kept links included: letting a whole folder go.
    /// Splits with its tabs end; the active tab moves on. Returns the removed tabs.
    pub fn remove_folder_and_tabs(&mut self, space: SpaceId, fid: FolderId) -> Result<Vec<TabId>, Refused> {
        let members = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            s.folder(fid).ok_or(Refused::NoSuchFolder)?.tabs.clone()
        };
        let active_gone = {
            let s = self.space_mut(space).expect("checked");
            s.folders.retain(|f| f.id != fid);
            s.splits.retain(|sp| !members.contains(&sp.a) && !members.contains(&sp.b));
            s.active.is_some_and(|a| members.contains(&a))
        };
        for tid in &members {
            self.tabs.remove(tid);
        }
        if active_gone {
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

    /// Duplicates folder `fid` right after itself: same section, colour and tabs (fresh ids, kept
    /// copies closed, regular copies live), named `Name (2)`. No owner: the copy is the person's.
    /// Returns the copy and its tabs.
    pub fn duplicate_folder(&mut self, space: SpaceId, fid: FolderId) -> Result<(FolderId, Vec<TabId>), Refused> {
        let mut af = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            let f = s.folder(fid).ok_or(Refused::NoSuchFolder)?;
            self.snapshot_archived_folder(f)
        };
        af.owner = None;
        af.task = None;
        if af.section == Section::Kept {
            for t in &mut af.tabs {
                // A copy starts at the kept link, not where its page wandered.
                if let Some(orig) = t.saved_url.take() {
                    t.url = orig;
                }
                if let Some(st) = t.saved_title.take() {
                    t.title = st;
                }
                t.open = false;
            }
        }
        Ok(self.insert_folder_copy(space, &af, Some(fid)))
    }

    /// Shows two of folder `fid`'s open tabs side by side: the active tab when it is in the folder
    /// (else the folder's first open tab), beside the next open tab after it (wrapping). Selects
    /// the pair. Refused (`TooFewTabs`) with fewer than two open tabs.
    pub fn split_in_folder(&mut self, space: SpaceId, fid: FolderId) -> Result<(TabId, TabId), Refused> {
        let (a, b) = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            let f = s.folder(fid).ok_or(Refused::NoSuchFolder)?;
            let open: Vec<TabId> = f.tabs.iter().copied().filter(|&t| self.is_tab_open(t)).collect();
            if open.len() < 2 {
                return Err(Refused::TooFewTabs);
            }
            let i = s.active.and_then(|a| open.iter().position(|&t| t == a)).unwrap_or(0);
            (open[i], open[(i + 1) % open.len()])
        };
        if self.space(space).and_then(|s| s.split_of(a)).is_some_and(|sp| sp.has(b)) {
            return Ok((a, b));
        }
        self.split(a, b, Side::Right)?;
        Ok((a, b))
    }

    // ---- Waiting folders and putting a folder back -------------------------------------------

    /// The first folder an agent handed back that still waits for an answer: in the current
    /// space first, then in the other normal spaces (none from inside private browsing).
    pub fn waiting_folder(&self) -> Option<(SpaceId, FolderId)> {
        let waits = |s: &Space| s.folders.iter().find(|f| f.owner.as_ref().is_some_and(|o| o.done)).map(|f| (s.id, f.id));
        waits(self.current()).or_else(|| if self.in_private() { None } else { self.spaces.iter().filter(|s| !s.private).find_map(waits) })
    }

    /// Folder `fid` of `space` as it stands (names, addresses, kept origins, colour, owner), with
    /// its place among the space's folders: what `put_back_folder` needs to bring it back.
    pub fn folder_snapshot(&self, space: SpaceId, fid: FolderId) -> Option<(ArchivedFolder, usize)> {
        let s = self.space(space)?;
        let at = s.folders.iter().position(|f| f.id == fid)?;
        Some((self.snapshot_archived_folder(&s.folders[at]), at))
    }

    /// Brings a folder back from a snapshot, at `position` (clamped) in `space`, with fresh ids.
    /// Refused (`NoSuchSpace`) when the space is gone.
    pub fn put_back_folder(&mut self, space: SpaceId, af: &ArchivedFolder, position: usize) -> Result<(FolderId, Vec<TabId>), Refused> {
        self.space(space).ok_or(Refused::NoSuchSpace)?;
        Ok(self.insert_folder_copy_at(space, af, Some(position)))
    }
}

/// Marks the task of a folder whose run is still going as stopped, before the run is taken away.
pub(super) fn stop_task(f: &mut Folder) {
    let running = f.owner.as_ref().is_some_and(|o| !o.done);
    if let Some(t) = f.task.as_mut()
        && running
        && t.outcome.is_none()
    {
        t.outcome = Some(crate::agent_task::Outcome::Stopped);
    }
}
