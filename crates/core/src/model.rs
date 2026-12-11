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
        let title = self.title.trim();
        if !title.is_empty() {
            // For PDFs with no /Title metadata, Chromium reports the raw URL or host/path;
            // show the decoded filename instead.
            if crate::url::is_pdf_url(&self.url)
                && (title == self.url || title == crate::url::display(&self.url))
                && let Some(name) = crate::url::decode_file_name(&self.url)
            {
                return name;
            }
            return self.title.clone();
        }
        if crate::url::is_file(&self.url)
            && let Some(name) = crate::url::decode_file_name(&self.url)
        {
            return name;
        }
        crate::url::host(&self.url).unwrap_or_else(|| self.url.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Space {
    pub id: SpaceId,
    pub name: String,
    /// Index into the palette: the space's colour unless it picked its own (`color`).
    pub hue: usize,
    /// A colour picked for this space (`#rrggbb`), over its palette colour.
    pub color: Option<String>,
    pub pinned: Vec<TabId>,
    pub tabs: Vec<TabId>,
    pub active: Option<TabId>,
    /// The private session: its pages get their own throwaway cookie jar, never enter history
    /// or the saved session, and are all forgotten when it ends. At most one space is private.
    pub private: bool,
    /// Pairs of this space's tabs shown together (see [`Split`]).
    pub splits: Vec<Split>,
}

/// How a split's two pages sit: side by side (`Row`) or stacked (`Column`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Axis {
    #[default]
    Row,
    Column,
}

impl Axis {
    pub fn flipped(self) -> Axis {
        match self {
            Axis::Row => Axis::Column,
            Axis::Column => Axis::Row,
        }
    }
}

/// Where a tab goes beside another: the page's edge it was dropped on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub fn axis(self) -> Axis {
        match self {
            Side::Left | Side::Right => Axis::Row,
            Side::Top | Side::Bottom => Axis::Column,
        }
    }
    /// The tab placed on this side comes first (left or top).
    pub fn first(self) -> bool {
        matches!(self, Side::Left | Side::Top)
    }
}

/// Two tabs of one space shown at once: `a` on the left (or top), `b` on the right (or bottom).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Split {
    pub a: TabId,
    pub b: TabId,
    pub axis: Axis,
    /// `a`'s share of the card, in thousandths ([`Split::EVEN`] by default), dragged with the
    /// divider between them; kept within [`Split::MIN`] and [`Split::MAX`].
    pub share: u16,
}

impl Split {
    pub const EVEN: u16 = 500;
    pub const MIN: u16 = 200;
    pub const MAX: u16 = 800;

    pub fn has(&self, id: TabId) -> bool {
        self.a == id || self.b == id
    }
    /// The other tab of the pair.
    pub fn partner(&self, id: TabId) -> Option<TabId> {
        if self.a == id {
            Some(self.b)
        } else if self.b == id {
            Some(self.a)
        } else {
            None
        }
    }
}

impl Space {
    /// The space's colour: the one it picked, else its palette colour in `theme`.
    pub fn color<'a>(&'a self, theme: &'a crate::theme::Theme) -> &'a str {
        self.color.as_deref().unwrap_or_else(|| theme.space_color(self.hue))
    }
    /// The split `id` is in, if any.
    pub fn split_of(&self, id: TabId) -> Option<&Split> {
        self.splits.iter().find(|s| s.has(id))
    }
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
    /// A tab split with itself.
    SameTab,
    /// Two tabs of different spaces.
    OtherSpace,
    NotSplit,
    /// A tab cannot move between the private session and a normal space: its page lives in
    /// one cookie jar or the other.
    AcrossPrivate,
    /// A space colour that is not `#rgb` or `#rrggbb`.
    BadColor,
}

/// A space's colour: one of the palette's, or one of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpaceColor {
    Palette(usize),
    Own(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Browser {
    pub spaces: Vec<Space>,
    pub tabs: BTreeMap<TabId, Tab>,
    pub active_space: SpaceId,
    /// The space the private session was opened from, where ending it goes back to.
    pub private_return: Option<SpaceId>,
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
            spaces: vec![Space { id, name: first_space.into(), hue: 0, color: None, pinned: vec![], tabs: vec![], active: None, private: false, splits: vec![] }],
            tabs: BTreeMap::new(),
            active_space: id,
            private_return: None,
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
        // A split ends with either tab; its partner stays on screen, full size.
        let partner = s.split_of(id).and_then(|sp| sp.partner(id));
        s.splits.retain(|sp| !sp.has(id));
        let list = s.list_of(id).expect("invariant: tab is in its space");
        let i = list.iter().position(|t| *t == id).expect("present");
        list.remove(i);
        let neighbour = list.get(i).or_else(|| i.checked_sub(1).and_then(|j| list.get(j))).copied();
        if was_active {
            s.active = partner.or(neighbour).or_else(|| s.tabs.last().copied()).or_else(|| s.pinned.last().copied());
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
            if s.private != self.space(from).is_some_and(|f| f.private) {
                return Err(Refused::AcrossPrivate);
            }
            let list = if pinned { &s.pinned } else { &s.tabs };
            list.len() - usize::from(list.contains(&id))
        };
        if index > room {
            return Err(Refused::IndexOutOfRange);
        }
        let src = self.space_mut(from).expect("invariant: tab's space exists");
        let was_active = src.active == Some(id);
        // Leaving its space ends its split (a pair is two tabs of one space), as closing does;
        // its partner keeps the screen.
        let partner = if from != space { src.split_of(id).and_then(|sp| sp.partner(id)) } else { None };
        if from != space {
            src.splits.retain(|sp| !sp.has(id));
        }
        let list = src.list_of(id).expect("invariant: tab is in its space");
        let i = list.iter().position(|t| *t == id).expect("present");
        list.remove(i);
        let neighbour = list.get(i).or_else(|| i.checked_sub(1).and_then(|j| list.get(j))).copied();
        let mut handed_to = None;
        if from != space && was_active {
            src.active = partner.or(neighbour).or_else(|| src.tabs.last().copied()).or_else(|| src.pinned.last().copied());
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

    /// Shows `other` beside `base`, on `side` of it, and makes `other` active. Either tab leaves
    /// the split it was in. Refused for one tab twice or tabs of two spaces.
    pub fn split(&mut self, base: TabId, other: TabId, side: Side) -> Result<(), Refused> {
        let space = self.tabs.get(&base).ok_or(Refused::NoSuchTab)?.space;
        let other_space = self.tabs.get(&other).ok_or(Refused::NoSuchTab)?.space;
        if base == other {
            return Err(Refused::SameTab);
        }
        if space != other_space {
            return Err(Refused::OtherSpace);
        }
        let now = self.tick();
        self.tabs.get_mut(&other).expect("present").last_active = now;
        let s = self.space_mut(space).expect("invariant");
        s.splits.retain(|sp| !sp.has(base) && !sp.has(other));
        let (a, b) = if side.first() { (other, base) } else { (base, other) };
        s.splits.push(Split { a, b, axis: side.axis(), share: Split::EVEN });
        s.active = Some(other);
        self.active_space = space;
        Ok(())
    }

    /// A tab dropped on a split's page: `new` takes the place of `keep`'s partner, `keep` stays
    /// where it is, the axis and divider stay, and `new` gets the keys. `new` leaves any other
    /// split; dropping the partner itself on `keep`'s place swaps the two.
    pub fn replace_in_split(&mut self, keep: TabId, new: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&keep).ok_or(Refused::NoSuchTab)?.space;
        let new_space = self.tabs.get(&new).ok_or(Refused::NoSuchTab)?.space;
        if keep == new {
            return Err(Refused::SameTab);
        }
        if space != new_space {
            return Err(Refused::OtherSpace);
        }
        let s = self.space(space).expect("invariant");
        let sp = *s.split_of(keep).ok_or(Refused::NotSplit)?;
        let now = self.tick();
        self.tabs.get_mut(&new).expect("present").last_active = now;
        let s = self.space_mut(space).expect("invariant");
        if sp.has(new) {
            let x = s.splits.iter_mut().find(|x| x.has(keep)).expect("found above");
            std::mem::swap(&mut x.a, &mut x.b);
            x.share = 1000 - x.share;
        } else {
            s.splits.retain(|x| !x.has(new));
            let x = s.splits.iter_mut().find(|x| x.has(keep)).expect("found above");
            if x.a == keep { x.b = new } else { x.a = new }
        }
        s.active = Some(new);
        self.active_space = space;
        Ok(())
    }

    /// Turns `id`'s split from side by side to stacked, or back.
    pub fn flip_split(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space_mut(space).expect("invariant");
        let sp = s.splits.iter_mut().find(|sp| sp.has(id)).ok_or(Refused::NotSplit)?;
        sp.axis = sp.axis.flipped();
        Ok(())
    }

    /// Swaps the two pages of `id`'s split (left for right, top for bottom).
    pub fn swap_split(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space_mut(space).expect("invariant");
        let sp = s.splits.iter_mut().find(|sp| sp.has(id)).ok_or(Refused::NotSplit)?;
        std::mem::swap(&mut sp.a, &mut sp.b);
        // Each page keeps its size: the other side's share is the rest.
        sp.share = 1000 - sp.share;
        Ok(())
    }

    /// Moves the divider of `id`'s split: `a`'s share, in thousandths, held to
    /// [`Split::MIN`]..=[`Split::MAX`] so neither page gets too small to use.
    pub fn resize_split(&mut self, id: TabId, share: u16) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space_mut(space).expect("invariant");
        let sp = s.splits.iter_mut().find(|sp| sp.has(id)).ok_or(Refused::NotSplit)?;
        sp.share = share.clamp(Split::MIN, Split::MAX);
        Ok(())
    }

    /// Ends `id`'s split: both tabs stay, shown one at a time again.
    pub fn unsplit(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space_mut(space).expect("invariant");
        let before = s.splits.len();
        s.splits.retain(|sp| !sp.has(id));
        if s.splits.len() == before {
            return Err(Refused::NotSplit);
        }
        Ok(())
    }

    /// What the current space shows: its active tab's split, if it is in one.
    pub fn active_split(&self) -> Option<Split> {
        let s = self.current();
        s.active.and_then(|a| s.split_of(a)).copied()
    }

    /// Gives space `id` a colour: a palette index, or a colour of its own (`#rgb` or
    /// `#rrggbb`, kept as written). Refused (`NoSuchSpace`, `BadColor`) and nothing changes
    /// when the space is gone or the colour is not one.
    pub fn set_color(&mut self, id: SpaceId, color: SpaceColor) -> Result<(), Refused> {
        if let SpaceColor::Own(hex) = &color
            && !(hex.starts_with('#') && matches!(hex.len(), 4 | 7) && crate::theme::parse_hex(hex).is_some())
        {
            return Err(Refused::BadColor);
        }
        let sp = self.spaces.iter_mut().find(|s| s.id == id).ok_or(Refused::NoSuchSpace)?;
        match color {
            SpaceColor::Palette(i) => (sp.hue, sp.color) = (i, None),
            SpaceColor::Own(hex) => sp.color = Some(hex),
        }
        Ok(())
    }

    pub fn new_space(&mut self, name: &str) -> SpaceId {
        let id = SpaceId(self.fresh());
        // The private space takes no colour of the palette: a space made during it gets the
        // next one.
        let hue = self.spaces.iter().filter(|s| !s.private).count();
        // Before the private space, which stays last in the spaces bar.
        let at = self.spaces.iter().position(|s| s.private).unwrap_or(self.spaces.len());
        self.spaces.insert(at, Space { id, name: name.into(), hue, color: None, pinned: vec![], tabs: vec![], active: None, private: false, splits: vec![] });
        self.active_space = id;
        id
    }

    /// The private session's space, when one is open.
    pub fn private_space(&self) -> Option<SpaceId> {
        self.spaces.iter().find(|s| s.private).map(|s| s.id)
    }

    /// Whether `id` is a tab of the private session.
    pub fn is_private(&self, id: TabId) -> bool {
        let Some(t) = self.tabs.get(&id) else { return false };
        self.spaces.iter().any(|s| s.private && s.id == t.space)
    }

    /// The current space is the private one.
    pub fn in_private(&self) -> bool {
        self.current().private
    }

    /// Goes to the private session, opening one (an empty private space, last in the bar) when
    /// none is open. Remembers the normal space it came from, to go back there when it ends.
    /// Returns the private space and whether it is new.
    pub fn open_private(&mut self, name: &str) -> (SpaceId, bool) {
        if !self.in_private() {
            self.private_return = Some(self.active_space);
        }
        if let Some(id) = self.private_space() {
            self.active_space = id;
            return (id, false);
        }
        let id = SpaceId(self.fresh());
        let hue = self.spaces.len();
        self.spaces.push(Space { id, name: name.into(), hue, color: None, pinned: vec![], tabs: vec![], active: None, private: true, splits: vec![] });
        self.active_space = id;
        (id, true)
    }

    /// Ends the private session: removes its space and every tab in it, and goes back to the
    /// space it was opened from (else the first). Returns the tabs it closed, in sidebar order.
    /// Refused (`NoSuchSpace`) when no private session is open.
    pub fn end_private(&mut self) -> Result<Vec<TabId>, Refused> {
        let i = self.spaces.iter().position(|s| s.private).ok_or(Refused::NoSuchSpace)?;
        let s = self.spaces.remove(i);
        let closed: Vec<TabId> = s.ordered().collect();
        for t in &closed {
            self.tabs.remove(t);
        }
        let back = self.private_return.take().filter(|r| self.space(*r).is_some());
        if self.active_space == s.id || back.is_none() && self.space(self.active_space).is_none() {
            self.active_space = back.unwrap_or(self.spaces[0].id);
        }
        Ok(closed)
    }

    pub fn switch_space(&mut self, id: SpaceId) -> Result<(), Refused> {
        let to = self.space(id).ok_or(Refused::NoSuchSpace)?;
        self.enter(id, to.private);
        Ok(())
    }

    /// Makes `id` the active space. Going into the private space from a normal one remembers
    /// that one: ending private browsing goes back there.
    fn enter(&mut self, id: SpaceId, private: bool) {
        if private && !self.in_private() {
            self.private_return = Some(self.active_space);
        }
        self.active_space = id;
    }

    /// Steps to the neighbouring space, wrapping. `dir` is +1 or -1.
    pub fn cycle_space(&mut self, dir: isize) {
        let n = self.spaces.len() as isize;
        let i = self.spaces.iter().position(|s| s.id == self.active_space).unwrap_or(0) as isize;
        let j = (i + dir).rem_euclid(n) as usize;
        self.enter(self.spaces[j].id, self.spaces[j].private);
    }

    /// Closes a space and every tab in it. The last space cannot be closed.
    pub fn close_space(&mut self, id: SpaceId) -> Result<Vec<TabId>, Refused> {
        let sp = self.space(id).ok_or(Refused::NoSuchSpace)?;
        if sp.private {
            return self.end_private();
        }
        // The last normal space stays (a private one beside it does not count).
        if self.spaces.iter().filter(|s| !s.private).count() == 1 {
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
            if self.current().private {
                // Never land in the private session by deleting a normal space.
                self.active_space = self.spaces.iter().rev().find(|s| !s.private).expect("a normal space stays").id;
            }
        }
        if self.private_return == Some(id) {
            self.private_return = self.spaces.iter().find(|s| !s.private).map(|s| s.id);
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
            let mut paired = std::collections::BTreeSet::new();
            for sp in &s.splits {
                if sp.a == sp.b {
                    bad.push(format!("split of {:?} with itself", sp.a));
                }
                if !(Split::MIN..=Split::MAX).contains(&sp.share) {
                    bad.push(format!("split share {} out of range", sp.share));
                }
                for t in [sp.a, sp.b] {
                    if !s.contains(t) {
                        bad.push(format!("split tab {t:?} not in space {:?}", s.id));
                    }
                    if !paired.insert(t) {
                        bad.push(format!("tab {t:?} in two splits"));
                    }
                }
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
        let private = self.spaces.iter().filter(|s| s.private).count();
        if private > 1 {
            bad.push(format!("{private} private spaces"));
        }
        if !self.spaces.is_empty() && private == self.spaces.len() {
            bad.push("only a private space".into());
        }
        if let Some(r) = self.private_return
            && self.space(r).is_none_or(|s| s.private)
        {
            bad.push(format!("private session returns to {r:?}, not a normal space"));
        }
        bad
    }
}

#[cfg(test)]
mod tests;
