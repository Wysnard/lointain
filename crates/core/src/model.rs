//! Spaces and tabs: the browser's state and every step that changes it.
//!
//! Each step checks its precondition and returns `Err(Refused)` without touching the state
//! when it does not hold, so a refused step is always a no-op. `Browser::check` states the
//! invariants; tests and the property checker call it after every step.

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TabId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpaceId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub id: TabId,
    pub space: SpaceId,
    pub url: String,
    pub title: String,
    pub loading: bool,
    /// Monotonic counter of the last time this tab was selected; drives "recent" ranking.
    pub last_active: u64,
}

impl Tab {
    /// What the sidebar shows: the title when the page gave one, else the host.
    pub fn label(&self) -> String {
        if !self.title.trim().is_empty() {
            return self.title.clone();
        }
        crate::url::host(&self.url).unwrap_or_else(|| self.url.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Space {
    pub id: SpaceId,
    pub name: String,
    /// Index into the theme's space palette.
    pub hue: usize,
    pub pinned: Vec<TabId>,
    pub tabs: Vec<TabId>,
    pub active: Option<TabId>,
}

impl Space {
    pub fn contains(&self, id: TabId) -> bool {
        self.pinned.contains(&id) || self.tabs.contains(&id)
    }
    /// Pinned tabs first, then today's tabs: the order the sidebar draws.
    pub fn ordered(&self) -> impl Iterator<Item = TabId> + '_ {
        self.pinned.iter().chain(self.tabs.iter()).copied()
    }
    fn list_of(&mut self, id: TabId) -> Option<&mut Vec<TabId>> {
        if self.pinned.contains(&id) {
            Some(&mut self.pinned)
        } else if self.tabs.contains(&id) {
            Some(&mut self.tabs)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    NoSuchTab,
    NoSuchSpace,
    IndexOutOfRange,
    LastSpace,
    AlreadyPinned,
    NotPinned,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Browser {
    pub spaces: Vec<Space>,
    pub tabs: BTreeMap<TabId, Tab>,
    pub active_space: SpaceId,
    next_id: u64,
    clock: u64,
}

impl Default for Browser {
    fn default() -> Self {
        Self::new("Personal")
    }
}

impl Browser {
    pub fn new(first_space: &str) -> Self {
        let id = SpaceId(1);
        Self {
            spaces: vec![Space { id, name: first_space.into(), hue: 0, pinned: vec![], tabs: vec![], active: None }],
            tabs: BTreeMap::new(),
            active_space: id,
            next_id: 2,
            clock: 0,
        }
    }

    /// The browser a first run starts with: one space per name (the first active, none with
    /// tabs). `names` empty gives one "Personal" space.
    pub fn first_run(names: &[String]) -> Self {
        let personal = ["Personal".to_string()];
        let names = if names.is_empty() { &personal[..] } else { names };
        let mut b = Browser::new(&names[0]);
        let first = b.active_space;
        for n in &names[1..] {
            b.new_space(n);
        }
        let _ = b.switch_space(first);
        b
    }

    fn fresh(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    pub fn space(&self, id: SpaceId) -> Option<&Space> {
        self.spaces.iter().find(|s| s.id == id)
    }
    fn space_mut(&mut self, id: SpaceId) -> Option<&mut Space> {
        self.spaces.iter_mut().find(|s| s.id == id)
    }
    pub fn current(&self) -> &Space {
        self.space(self.active_space).expect("invariant: active space exists")
    }
    pub fn active_tab(&self) -> Option<&Tab> {
        self.current().active.and_then(|id| self.tabs.get(&id))
    }
    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.get(&id)
    }
    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.get_mut(&id)
    }

    /// Opens `url` in `space` after its active tab (or at the end) and makes it active.
    pub fn new_tab(&mut self, space: SpaceId, url: &str) -> Result<TabId, Refused> {
        let at = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            match s.active.and_then(|a| s.tabs.iter().position(|t| *t == a)) {
                Some(i) => i + 1,
                None => s.tabs.len(),
            }
        };
        let id = TabId(self.fresh());
        let now = self.tick();
        self.tabs.insert(id, Tab { id, space, url: url.into(), title: String::new(), loading: true, last_active: now });
        let s = self.space_mut(space).expect("checked");
        s.tabs.insert(at, id);
        s.active = Some(id);
        self.active_space = space;
        Ok(id)
    }

    /// Closes a tab. When it was active, the next tab in the same list takes over, else the
    /// previous one, else the other list, else none.
    pub fn close_tab(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space_mut(space).expect("invariant: tab's space exists");
        let was_active = s.active == Some(id);
        let list = s.list_of(id).expect("invariant: tab is in its space");
        let i = list.iter().position(|t| *t == id).expect("present");
        list.remove(i);
        let neighbour = list.get(i).or_else(|| i.checked_sub(1).and_then(|j| list.get(j))).copied();
        if was_active {
            s.active = neighbour.or_else(|| s.tabs.last().copied()).or_else(|| s.pinned.last().copied());
        }
        self.tabs.remove(&id);
        if was_active && let Some(next) = self.space(space).and_then(|s| s.active) {
            let now = self.tick();
            if let Some(t) = self.tabs.get_mut(&next) {
                t.last_active = now;
            }
        }
        Ok(())
    }

    /// Makes `id` active and its space the current one.
    pub fn select_tab(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let now = self.tick();
        self.tabs.get_mut(&id).expect("present").last_active = now;
        self.space_mut(space).expect("invariant").active = Some(id);
        self.active_space = space;
        Ok(())
    }

    /// Moves a tab within its own list (pinned or today) to `to`.
    pub fn move_tab(&mut self, id: TabId, to: usize) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space_mut(space).expect("invariant");
        let list = s.list_of(id).expect("invariant");
        if to >= list.len() {
            return Err(Refused::IndexOutOfRange);
        }
        let i = list.iter().position(|t| *t == id).expect("present");
        let t = list.remove(i);
        list.insert(to, t);
        Ok(())
    }

    /// Moves a tab one place up (`-1`) or down (`1`) within its list (pinned or not).
    pub fn nudge_tab(&mut self, id: TabId, by: isize) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space_mut(space).expect("invariant");
        let list = s.list_of(id).expect("invariant");
        let i = list.iter().position(|t| *t == id).expect("present");
        let to = i.checked_add_signed(by).filter(|to| *to < list.len()).ok_or(Refused::IndexOutOfRange)?;
        self.move_tab(id, to)
    }

    /// Puts a tab at `index` of `space`'s pinned list (`pinned`) or today list: every drop in
    /// the sidebar is this one step (reorder, pin, unpin, move to another space). `index` counts
    /// the target list without the tab, so `0..=len` is allowed and anything past it is refused.
    ///
    /// When the tab leaves its space and was that space's active tab, the space picks the
    /// neighbour as closing would. The tab becomes active where it lands only when that space
    /// had no active tab. The current space never changes.
    pub fn place_tab(&mut self, id: TabId, space: SpaceId, pinned: bool, index: usize) -> Result<(), Refused> {
        let from = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let room = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            let list = if pinned { &s.pinned } else { &s.tabs };
            list.len() - usize::from(list.contains(&id))
        };
        if index > room {
            return Err(Refused::IndexOutOfRange);
        }
        let src = self.space_mut(from).expect("invariant: tab's space exists");
        let was_active = src.active == Some(id);
        let list = src.list_of(id).expect("invariant: tab is in its space");
        let i = list.iter().position(|t| *t == id).expect("present");
        list.remove(i);
        let neighbour = list.get(i).or_else(|| i.checked_sub(1).and_then(|j| list.get(j))).copied();
        let mut handed_to = None;
        if from != space && was_active {
            src.active = neighbour.or_else(|| src.tabs.last().copied()).or_else(|| src.pinned.last().copied());
            handed_to = src.active;
        }
        let dst = self.space_mut(space).expect("checked");
        if pinned { &mut dst.pinned } else { &mut dst.tabs }.insert(index, id);
        if from != space && dst.active.is_none() {
            dst.active = Some(id);
        }
        self.tabs.get_mut(&id).expect("present").space = space;
        if let Some(next) = handed_to {
            let now = self.tick();
            if let Some(t) = self.tabs.get_mut(&next) {
                t.last_active = now;
            }
        }
        Ok(())
    }

    pub fn pin(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space_mut(space).expect("invariant");
        if s.pinned.contains(&id) {
            return Err(Refused::AlreadyPinned);
        }
        s.tabs.retain(|t| *t != id);
        s.pinned.push(id);
        Ok(())
    }

    pub fn unpin(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space_mut(space).expect("invariant");
        if !s.pinned.contains(&id) {
            return Err(Refused::NotPinned);
        }
        s.pinned.retain(|t| *t != id);
        s.tabs.insert(0, id);
        Ok(())
    }

    pub fn new_space(&mut self, name: &str) -> SpaceId {
        let id = SpaceId(self.fresh());
        let hue = self.spaces.len();
        self.spaces.push(Space { id, name: name.into(), hue, pinned: vec![], tabs: vec![], active: None });
        self.active_space = id;
        id
    }

    pub fn switch_space(&mut self, id: SpaceId) -> Result<(), Refused> {
        self.space(id).ok_or(Refused::NoSuchSpace)?;
        self.active_space = id;
        Ok(())
    }

    /// Steps to the neighbouring space, wrapping. `dir` is +1 or -1.
    pub fn cycle_space(&mut self, dir: isize) {
        let n = self.spaces.len() as isize;
        let i = self.spaces.iter().position(|s| s.id == self.active_space).unwrap_or(0) as isize;
        let j = (i + dir).rem_euclid(n) as usize;
        self.active_space = self.spaces[j].id;
    }

    /// Closes a space and every tab in it. The last space cannot be closed.
    pub fn close_space(&mut self, id: SpaceId) -> Result<Vec<TabId>, Refused> {
        if self.spaces.len() == 1 {
            self.space(id).ok_or(Refused::NoSuchSpace)?;
            return Err(Refused::LastSpace);
        }
        let i = self.spaces.iter().position(|s| s.id == id).ok_or(Refused::NoSuchSpace)?;
        let s = self.spaces.remove(i);
        let closed: Vec<TabId> = s.ordered().collect();
        for t in &closed {
            self.tabs.remove(t);
        }
        if self.active_space == id {
            self.active_space = self.spaces[i.min(self.spaces.len() - 1)].id;
        }
        Ok(closed)
    }

    pub fn rename_space(&mut self, id: SpaceId, name: &str) -> Result<(), Refused> {
        self.space_mut(id).ok_or(Refused::NoSuchSpace)?.name = name.into();
        Ok(())
    }

    /// The invariants, as a list of what is wrong (empty when all hold).
    pub fn check(&self) -> Vec<String> {
        let mut bad = vec![];
        if self.spaces.is_empty() {
            bad.push("no space".into());
        }
        if self.space(self.active_space).is_none() {
            bad.push(format!("active space {:?} missing", self.active_space));
        }
        let mut seen = std::collections::BTreeSet::new();
        for s in &self.spaces {
            for t in s.ordered() {
                if !seen.insert(t) {
                    bad.push(format!("tab {t:?} listed twice"));
                }
                match self.tabs.get(&t) {
                    None => bad.push(format!("tab {t:?} listed but not stored")),
                    Some(tab) if tab.space != s.id => bad.push(format!("tab {t:?} in {:?} says {:?}", s.id, tab.space)),
                    _ => {}
                }
            }
            if let Some(a) = s.active
                && !s.contains(a)
            {
                bad.push(format!("active tab {a:?} not in space {:?}", s.id));
            }
            if s.active.is_none() && (s.pinned.len() + s.tabs.len()) > 0 && self.spaces.len() > 0 {
                // Allowed: a space may have tabs and nothing selected (after switching in).
            }
        }
        for id in self.tabs.keys() {
            if !seen.contains(id) {
                bad.push(format!("tab {id:?} stored but in no space"));
            }
        }
        let mut ids = std::collections::BTreeSet::new();
        for s in &self.spaces {
            if !ids.insert(s.id) {
                bad.push(format!("space {:?} twice", s.id));
            }
        }
        bad
    }
}

#[cfg(test)]
mod tests;
