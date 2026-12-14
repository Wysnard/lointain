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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FolderId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArchiveId(pub u64);

/// Maximum character length of a sidebar folder name.
pub const MAX_FOLDER_NAME: usize = 32;

/// Maximum character length of a Space name (in Unicode scalar values, aligned with Space creation).
pub const MAX_SPACE_NAME: usize = 40;

/// Which sidebar section a folder belongs to (single-level folders exist in both).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Kept,
    Regular,
}

/// A collapsible single-level folder inside a space's Kept or Regular section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub id: FolderId,
    pub name: String,
    pub section: Section,
    pub open: bool,
    pub tabs: Vec<TabId>,
}

/// The three sidebar tab tiers inside a space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TabKind {
    Pinned,
    Kept,
    Regular,
}

/// Where a tab sits inside its space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Placement {
    Pinned,
    Kept,
    Folder(FolderId),
    Regular,
}

/// What closing a tab's page (`Cmd+W`, direct `×` / `−`) did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseOutcome {
    /// A regular tab was removed from the space.
    Removed,
    /// A pinned or kept tab's running page closed; its muted link remains in the space.
    KeptClosed,
}

/// Compares two URLs as the same page (folding a trailing slash on a bare origin only).
pub fn same_page_url(a: &str, b: &str) -> bool {
    let trim = |u: &str| -> String {
        let t = u.strip_suffix('/').unwrap_or(u);
        if t.matches('/').count() <= 2 { t.to_string() } else { u.to_string() }
    };
    a == b || trim(a) == trim(b)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub id: TabId,
    pub space: SpaceId,
    pub url: String,
    pub title: String,
    pub loading: bool,
    /// Monotonic counter of the last time this tab was selected; drives "recent" ranking.
    pub last_active: u64,
    /// Whether this tab has an open running page (`false` = closed/muted pinned or kept link).
    pub open: bool,
    /// Original saved URL remembered separately from in-tab navigation for pinned and kept tabs.
    /// Always `Some` for pinned/kept tabs and `None` for regular tabs.
    pub saved_url: Option<String>,
    /// Original saved title for pinned and kept tabs, restored on return or reopen.
    pub saved_title: Option<String>,
}

impl Tab {
    /// True when a pinned or kept tab is currently open and has navigated away from its saved URL.
    pub fn is_away(&self) -> bool {
        self.open && self.saved_url.as_deref().is_some_and(|orig| !same_page_url(orig, &self.url))
    }

    /// The preserved origin URL when this tab is pinned or kept, else its current URL.
    pub fn original_url(&self) -> &str {
        self.saved_url.as_deref().unwrap_or(&self.url)
    }

    /// Borrowed or owned display label for the tab (zero allocation in the common titled case).
    pub fn label_cow(&self) -> std::borrow::Cow<'_, str> {
        use std::borrow::Cow;
        // PDFs often carry junk internal metadata ("Microsoft Word - draft.docx") or raw URLs;
        // always show the clean decoded filename as the tab label when available.
        if crate::url::is_pdf_url(&self.url)
            && let Some(name) = crate::url::decode_file_name(&self.url)
        {
            return Cow::Owned(name);
        }
        if !self.title.trim().is_empty() {
            return Cow::Borrowed(&self.title);
        }
        if !self.open
            && let Some(st) = &self.saved_title
            && !st.trim().is_empty()
        {
            return Cow::Borrowed(st);
        }
        if crate::url::is_file(&self.url)
            && let Some(name) = crate::url::decode_file_name(&self.url)
        {
            return Cow::Owned(name);
        }
        match crate::url::host_str(&self.url) {
            Some(h) => Cow::Borrowed(h),
            None => Cow::Borrowed(&self.url),
        }
    }

    /// What the sidebar shows: the title when the page gave one, else the host.
    pub fn label(&self) -> String {
        self.label_cow().into_owned()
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
    /// Space-local pinned tiles at the top of the sidebar.
    pub pinned: Vec<TabId>,
    /// Loose preserved links between pinned tiles and regular tabs.
    pub kept: Vec<TabId>,
    /// Single-level collapsible folders in either `Section::Kept` or `Section::Regular`.
    pub folders: Vec<Folder>,
    /// Loose regular tabs below the New tab row.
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
    pub fn folder(&self, id: FolderId) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }
    pub fn folder_mut(&mut self, id: FolderId) -> Option<&mut Folder> {
        self.folders.iter_mut().find(|f| f.id == id)
    }
    /// The folder containing `id`, if any.
    pub fn folder_of(&self, id: TabId) -> Option<&Folder> {
        self.folders.iter().find(|f| f.tabs.contains(&id))
    }
    /// All folders in `section`, in sidebar order.
    pub fn folders_in(&self, section: Section) -> impl Iterator<Item = &Folder> + '_ {
        self.folders.iter().filter(move |f| f.section == section)
    }
    /// Which tier `id` belongs to in this space.
    pub fn tab_kind(&self, id: TabId) -> Option<TabKind> {
        if self.pinned.contains(&id) {
            Some(TabKind::Pinned)
        } else if self.kept.contains(&id) {
            Some(TabKind::Kept)
        } else if let Some(f) = self.folder_of(id) {
            Some(match f.section {
                Section::Kept => TabKind::Kept,
                Section::Regular => TabKind::Regular,
            })
        } else if self.tabs.contains(&id) {
            Some(TabKind::Regular)
        } else {
            None
        }
    }
    /// True when `id` is pinned or kept (loose or in a kept folder).
    pub fn is_preserved(&self, id: TabId) -> bool {
        matches!(self.tab_kind(id), Some(TabKind::Pinned | TabKind::Kept))
    }
    /// Exact placement and list index of `id` inside this space.
    pub fn placement_of(&self, id: TabId) -> Option<(Placement, usize)> {
        if let Some(i) = self.pinned.iter().position(|t| *t == id) {
            return Some((Placement::Pinned, i));
        }
        if let Some(i) = self.kept.iter().position(|t| *t == id) {
            return Some((Placement::Kept, i));
        }
        for f in &self.folders {
            if let Some(i) = f.tabs.iter().position(|t| *t == id) {
                return Some((Placement::Folder(f.id), i));
            }
        }
        if let Some(i) = self.tabs.iter().position(|t| *t == id) {
            return Some((Placement::Regular, i));
        }
        None
    }
    pub fn contains(&self, id: TabId) -> bool {
        self.tab_kind(id).is_some()
    }
    /// True when this space has no pinned, kept, foldered, or regular tabs.
    pub fn is_empty(&self) -> bool {
        self.pinned.is_empty()
            && self.kept.is_empty()
            && self.tabs.is_empty()
            && self.folders.iter().all(|f| f.tabs.is_empty())
    }
    /// True when the kept section has any loose kept links or kept folders.
    pub fn has_kept_content(&self) -> bool {
        !self.kept.is_empty() || self.folders.iter().any(|f| f.section == Section::Kept)
    }
    /// All tabs in exact sidebar visual order: pinned, loose kept, kept folders, regular folders,
    /// loose regular.
    pub fn ordered(&self) -> impl Iterator<Item = TabId> + '_ {
        self.pinned
            .iter()
            .chain(self.kept.iter())
            .chain(self.folders.iter().filter(|f| f.section == Section::Kept).flat_map(|f| f.tabs.iter()))
            .chain(self.folders.iter().filter(|f| f.section == Section::Regular).flat_map(|f| f.tabs.iter()))
            .chain(self.tabs.iter())
            .copied()
    }
    fn list_of(&mut self, id: TabId) -> Option<&mut Vec<TabId>> {
        if self.pinned.contains(&id) {
            return Some(&mut self.pinned);
        }
        if self.kept.contains(&id) {
            return Some(&mut self.kept);
        }
        if let Some(idx) = self.folders.iter().position(|f| f.tabs.contains(&id)) {
            return Some(&mut self.folders[idx].tabs);
        }
        if self.tabs.contains(&id) {
            return Some(&mut self.tabs);
        }
        None
    }
    fn list_for(&self, target: Placement) -> Option<&Vec<TabId>> {
        match target {
            Placement::Pinned => Some(&self.pinned),
            Placement::Kept => Some(&self.kept),
            Placement::Folder(fid) => self.folder(fid).map(|f| &f.tabs),
            Placement::Regular => Some(&self.tabs),
        }
    }
    /// Compact truthful summary of tabs, kept links (including pins), and folders in this Space.
    pub fn counts_label(&self) -> String {
        let regular = self.tabs.len()
            + self
                .folders_in(Section::Regular)
                .map(|f| f.tabs.len())
                .sum::<usize>();
        let kept = self.pinned.len()
            + self.kept.len()
            + self
                .folders_in(Section::Kept)
                .map(|f| f.tabs.len())
                .sum::<usize>();
        format_space_counts(regular, kept, self.folders.len())
    }
    fn list_for_mut(&mut self, target: Placement) -> Option<&mut Vec<TabId>> {
        match target {
            Placement::Pinned => Some(&mut self.pinned),
            Placement::Kept => Some(&mut self.kept),
            Placement::Folder(fid) => self.folder_mut(fid).map(|f| &mut f.tabs),
            Placement::Regular => Some(&mut self.tabs),
        }
    }
}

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

/// Formats concise counts for an archived or active Space (`"3 tabs · 2 kept links"` plus folder count when present).
pub fn format_space_counts(regular_tabs: usize, kept_links: usize, folders: usize) -> String {
    let mut s = format!(
        "{regular_tabs} tab{} · {kept_links} kept link{}",
        if regular_tabs == 1 { "" } else { "s" },
        if kept_links == 1 { "" } else { "s" }
    );
    if folders > 0 {
        s.push_str(&format!(" · {folders} folder{}", if folders == 1 { "" } else { "s" }));
    }
    s
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    NoSuchTab,
    NoSuchSpace,
    NoSuchFolder,
    NoSuchArchive,
    IndexOutOfRange,
    LastSpace,
    AlreadyPinned,
    NotPinned,
    AlreadyKept,
    AlreadyRegular,
    AlreadyClosed,
    NotPreserved,
    NotAway,
    EmptyFolderName,
    EmptySpaceName,
    DuplicateFolderName,
    /// A tab split with itself.
    SameTab,
    /// Two tabs of different spaces.
    OtherSpace,
    /// A restored pair would reuse a tab that already belongs to a split.
    AlreadySplit,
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
    /// Normal spaces stowed out of active navigation and normal search (oldest first).
    pub archived: Vec<ArchivedSpace>,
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
            spaces: vec![Space {
                id,
                name: first_space.into(),
                hue: crate::theme::DEFAULT_SPACE_HUE,
                color: None,
                pinned: vec![],
                kept: vec![],
                folders: vec![],
                tabs: vec![],
                active: None,
                private: false,
                splits: vec![],
            }],
            tabs: BTreeMap::new(),
            active_space: id,
            private_return: None,
            archived: vec![],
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

    pub(crate) fn alloc_id(&mut self) -> u64 {
        self.fresh()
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

    fn is_tab_open(&self, id: TabId) -> bool {
        self.tabs.get(&id).is_some_and(|t| t.open)
    }

    /// Picks the next open tab in `space` when its active tab closes or leaves: split partner,
    /// then same-list neighbour, then last open regular tab, then regular folders, then kept,
    /// then pinned, else `None` (Start screen). Never selects a closed/muted preserved link.
    fn fallback_active(&self, space: SpaceId, partner: Option<TabId>, neighbour: Option<TabId>) -> Option<TabId> {
        let s = self.space(space)?;
        let open = |id: TabId| s.contains(id) && self.is_tab_open(id);
        if let Some(p) = partner.filter(|&id| open(id)) {
            return Some(p);
        }
        if let Some(n) = neighbour.filter(|&id| open(id)) {
            return Some(n);
        }
        s.tabs
            .iter()
            .rev()
            .copied()
            .find(|&id| open(id))
            .or_else(|| {
                s.folders
                    .iter()
                    .filter(|f| f.section == Section::Regular)
                    .rev()
                    .flat_map(|f| f.tabs.iter().rev())
                    .copied()
                    .find(|&id| open(id))
            })
            .or_else(|| s.kept.iter().rev().copied().find(|&id| open(id)))
            .or_else(|| {
                s.folders
                    .iter()
                    .filter(|f| f.section == Section::Kept)
                    .rev()
                    .flat_map(|f| f.tabs.iter().rev())
                    .copied()
                    .find(|&id| open(id))
            })
            .or_else(|| s.pinned.iter().rev().copied().find(|&id| open(id)))
    }

    fn apply_tab_kind(tab: &mut Tab, preserved: bool) {
        if preserved {
            if tab.saved_url.is_none() {
                tab.saved_url = Some(tab.url.clone());
                tab.saved_title = (!tab.title.trim().is_empty()).then(|| tab.title.clone());
            }
        } else {
            tab.saved_url = None;
            tab.saved_title = None;
            tab.open = true;
        }
    }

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
        self.tabs.insert(
            id,
            Tab {
                id,
                space,
                url: url.into(),
                title: String::new(),
                loading: true,
                last_active: now,
                open: true,
                saved_url: None,
                saved_title: None,
            },
        );
        let s = self.space_mut(space).expect("checked");
        s.tabs.insert(at, id);
        s.active = Some(id);
        self.active_space = space;
        Ok(id)
    }

    /// Removes a tab completely from its space (regular tab close, or explicit Remove from Space).
    /// When it was active, the next open neighbour takes over, else another open tab, else `None`.
    pub fn close_tab(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let (was_active, partner, neighbour) = {
            let s = self.space_mut(space).expect("invariant: tab's space exists");
            let was_active = s.active == Some(id);
            let partner = s.split_of(id).and_then(|sp| sp.partner(id));
            s.splits.retain(|sp| !sp.has(id));
            let list = s.list_of(id).expect("invariant: tab is in its space");
            let i = list.iter().position(|t| *t == id).expect("present");
            list.remove(i);
            let neighbour = list.get(i).or_else(|| i.checked_sub(1).and_then(|j| list.get(j))).copied();
            (was_active, partner, neighbour)
        };
        self.tabs.remove(&id);
        if was_active {
            let next = self.fallback_active(space, partner, neighbour);
            self.space_mut(space).expect("checked").active = next;
            if let Some(next) = next {
                let now = self.tick();
                if let Some(t) = self.tabs.get_mut(&next) {
                    t.last_active = now;
                }
            }
        }
        Ok(())
    }

    /// Closes a tab's running page (`Cmd+W`, direct `×` / `−`):
    /// - Regular tabs are removed completely (`CloseOutcome::Removed`).
    /// - Pinned and kept tabs close their running page, reset to their saved original URL/title,
    ///   end any split, and remain in the sidebar as muted links (`CloseOutcome::KeptClosed`).
    pub fn close_page(&mut self, id: TabId) -> Result<CloseOutcome, Refused> {
        let tab = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?;
        let space = tab.space;
        let preserved = self.space(space).expect("invariant").is_preserved(id);
        if !preserved {
            self.close_tab(id)?;
            return Ok(CloseOutcome::Removed);
        }
        if !tab.open {
            return Err(Refused::AlreadyClosed);
        }
        let (was_active, partner, neighbour) = {
            let tabs = &self.tabs;
            let s = self.spaces.iter_mut().find(|s| s.id == space).expect("invariant");
            let was_active = s.active == Some(id);
            let partner = s.split_of(id).and_then(|sp| sp.partner(id));
            s.splits.retain(|sp| !sp.has(id));
            let list = s.list_of(id).expect("invariant");
            let i = list.iter().position(|t| *t == id).expect("present");
            // Prefer the next open neighbour in the same list, else previous open.
            let neighbour = list[i + 1..]
                .iter()
                .chain(list[..i].iter().rev())
                .copied()
                .find(|&other| tabs.get(&other).is_some_and(|t| t.open));
            (was_active, partner, neighbour)
        };
        if let Some(t) = self.tabs.get_mut(&id) {
            t.open = false;
            t.loading = false;
            if let Some(orig) = t.saved_url.clone() {
                t.url = orig;
            }
            if let Some(title) = t.saved_title.clone() {
                t.title = title;
            }
        }
        if was_active {
            let next = self.fallback_active(space, partner, neighbour);
            self.space_mut(space).expect("checked").active = next;
            if let Some(next) = next {
                let now = self.tick();
                if let Some(t) = self.tabs.get_mut(&next) {
                    t.last_active = now;
                }
            }
        }
        Ok(CloseOutcome::KeptClosed)
    }

    /// Makes `id` active and its space the current one. Reopens a closed pinned/kept link.
    pub fn select_tab(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let now = self.tick();
        let tab = self.tabs.get_mut(&id).expect("present");
        if !tab.open {
            tab.open = true;
            if let Some(orig) = tab.saved_url.clone() {
                tab.url = orig;
            }
            if let Some(title) = tab.saved_title.clone() {
                tab.title = title;
            }
        }
        tab.last_active = now;
        self.space_mut(space).expect("invariant").active = Some(id);
        self.active_space = space;
        Ok(())
    }

    /// Returns a navigated-away pinned or kept tab back to its saved original URL and title.
    pub fn return_to_original(&mut self, id: TabId) -> Result<String, Refused> {
        let tab = self.tabs.get_mut(&id).ok_or(Refused::NoSuchTab)?;
        let orig = tab.saved_url.clone().ok_or(Refused::NotPreserved)?;
        if !tab.is_away() {
            return Err(Refused::NotAway);
        }
        tab.url = orig.clone();
        if let Some(st) = tab.saved_title.clone() {
            tab.title = st;
        }
        Ok(orig)
    }

    /// Updates a pinned or kept tab's saved original URL/title to its current page.
    pub fn update_saved_url(&mut self, id: TabId) -> Result<(), Refused> {
        let tab = self.tabs.get_mut(&id).ok_or(Refused::NoSuchTab)?;
        if tab.saved_url.is_none() {
            return Err(Refused::NotPreserved);
        }
        if !tab.is_away() {
            return Err(Refused::NotAway);
        }
        tab.saved_url = Some(tab.url.clone());
        tab.saved_title = (!tab.title.trim().is_empty()).then(|| tab.title.clone());
        Ok(())
    }

    /// Moves a tab within its own list (pinned, kept, folder, or regular) to `to`.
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

    /// Moves a tab one place up (`-1`) or down (`1`) within its list.
    pub fn nudge_tab(&mut self, id: TabId, by: isize) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space_mut(space).expect("invariant");
        let list = s.list_of(id).expect("invariant");
        let i = list.iter().position(|t| *t == id).expect("present");
        let to = i.checked_add_signed(by).filter(|to| *to < list.len()).ok_or(Refused::IndexOutOfRange)?;
        self.move_tab(id, to)
    }

    /// Places `id` at `index` of `target` inside `space` (reorder, keep, release, pin, unpin,
    /// move into/out of a folder, or move to another space). `index` counts the target list
    /// without `id`, so `0..=len` is allowed.
    ///
    /// Moving into a kept or pinned target preserves the tab (recording `saved_url` if it was
    /// regular, or keeping its existing `saved_url` if already preserved). Moving into a regular
    /// target releases it (`saved_url = None`, `open = true`).
    pub fn place_tab_at(&mut self, id: TabId, space: SpaceId, target: Placement, index: usize) -> Result<(), Refused> {
        let from = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let (room, target_preserved) = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            if s.private != self.space(from).is_some_and(|f| f.private) {
                return Err(Refused::AcrossPrivate);
            }
            let target_preserved = match target {
                Placement::Pinned | Placement::Kept => true,
                Placement::Regular => false,
                Placement::Folder(fid) => {
                    let f = s.folder(fid).ok_or(Refused::NoSuchFolder)?;
                    f.section == Section::Kept
                }
            };
            let list = s.list_for(target).ok_or(Refused::NoSuchFolder)?;
            let room = list.len() - usize::from(list.contains(&id));
            (room, target_preserved)
        };
        if index > room {
            return Err(Refused::IndexOutOfRange);
        }
        let (was_active, partner, neighbour) = {
            let src = self.space_mut(from).expect("invariant: tab's space exists");
            let was_active = src.active == Some(id);
            let partner = if from != space { src.split_of(id).and_then(|sp| sp.partner(id)) } else { None };
            if from != space {
                src.splits.retain(|sp| !sp.has(id));
            }
            let list = src.list_of(id).expect("invariant: tab is in its space");
            let i = list.iter().position(|t| *t == id).expect("present");
            list.remove(i);
            let neighbour = list.get(i).or_else(|| i.checked_sub(1).and_then(|j| list.get(j))).copied();
            (was_active, partner, neighbour)
        };
        let mut handed_to = None;
        if from != space && was_active {
            let next = self.fallback_active(from, partner, neighbour);
            self.space_mut(from).expect("checked").active = next;
            handed_to = next;
        }
        let tab = self.tabs.get_mut(&id).expect("present");
        tab.space = space;
        Self::apply_tab_kind(tab, target_preserved);
        let tab_open = tab.open;
        let dst = self.space_mut(space).expect("checked");
        if let Placement::Folder(fid) = target
            && let Some(f) = dst.folder_mut(fid)
        {
            f.open = true;
        }
        dst.list_for_mut(target).expect("checked").insert(index, id);
        if from != space && dst.active.is_none() && tab_open {
            dst.active = Some(id);
        }
        if let Some(next) = handed_to {
            let now = self.tick();
            if let Some(t) = self.tabs.get_mut(&next) {
                t.last_active = now;
            }
        }
        Ok(())
    }

    /// Puts a tab at `index` of `space`'s pinned list (`pinned`) or regular list.
    pub fn place_tab(&mut self, id: TabId, space: SpaceId, pinned: bool, index: usize) -> Result<(), Refused> {
        let target = if pinned { Placement::Pinned } else { Placement::Regular };
        self.place_tab_at(id, space, target, index)
    }

    /// Moves `id` to `dst_space`, retaining its tier (pinned → pinned, kept → loose kept,
    /// regular → loose regular). Never auto-keeps a regular tab.
    pub fn move_tab_to_space(&mut self, id: TabId, dst_space: SpaceId) -> Result<(), Refused> {
        let from = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let kind = self.space(from).expect("invariant").tab_kind(id).expect("present");
        let dst = self.space(dst_space).ok_or(Refused::NoSuchSpace)?;
        let (placement, idx) = match kind {
            TabKind::Pinned => (Placement::Pinned, dst.pinned.len()),
            TabKind::Kept => (Placement::Kept, dst.kept.len()),
            TabKind::Regular => (Placement::Regular, 0),
        };
        self.place_tab_at(id, dst_space, placement, idx)
    }

    /// Moves `ids` (in their given order) to `dst_space`, preserving each tab's tier
    /// (regular → top of `dst.tabs` in order, kept → end of `dst.kept` in order,
    /// pinned → end of `dst.pinned` in order). Never auto-keeps a regular tab or crosses
    /// the private browsing boundary. Atomic on precondition failure.
    pub fn move_tabs_to_space(&mut self, ids: &[TabId], dst_space: SpaceId) -> Result<(), Refused> {
        if ids.is_empty() {
            return Ok(());
        }
        let dst_private = self.space(dst_space).ok_or(Refused::NoSuchSpace)?.private;
        let mut seen = std::collections::BTreeSet::new();
        let mut plan: Vec<(TabId, TabKind)> = Vec::with_capacity(ids.len());
        let mut from_space: Option<SpaceId> = None;
        for &id in ids {
            if !seen.insert(id) {
                return Err(Refused::SameTab);
            }
            let from = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
            if let Some(prev) = from_space {
                if prev != from {
                    return Err(Refused::OtherSpace);
                }
            } else {
                from_space = Some(from);
            }
            let src = self.space(from).expect("invariant");
            if src.private != dst_private {
                return Err(Refused::AcrossPrivate);
            }
            let kind = src.tab_kind(id).ok_or(Refused::NoSuchTab)?;
            plan.push((id, kind));
        }
        if from_space == Some(dst_space) {
            return Ok(());
        }
        let mut reg_idx = 0usize;
        for (id, kind) in plan {
            let dst = self.space(dst_space).expect("checked");
            let (placement, idx) = match kind {
                TabKind::Pinned => (Placement::Pinned, dst.pinned.len()),
                TabKind::Kept => (Placement::Kept, dst.kept.len()),
                TabKind::Regular => {
                    let i = reg_idx.min(dst.tabs.len());
                    reg_idx += 1;
                    (Placement::Regular, i)
                }
            };
            self.place_tab_at(id, dst_space, placement, idx)?;
        }
        Ok(())
    }

    /// Re-inserts a previously removed tab (for targeted Undo) into `space` at `target`/`index`,
    /// falling back to `fallback_section` if a target folder no longer exists.
    pub fn restore_removed_tab(
        &mut self,
        mut tab: Tab,
        space: SpaceId,
        target: Placement,
        index: usize,
        fallback_section: Section,
    ) -> Result<(), Refused> {
        if self.tabs.contains_key(&tab.id) {
            return Err(Refused::SameTab);
        }
        let actual_target = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            match target {
                Placement::Folder(fid) if s.folder(fid).is_none() => match fallback_section {
                    Section::Kept => Placement::Kept,
                    Section::Regular => Placement::Regular,
                },
                other => other,
            }
        };
        let target_preserved = match actual_target {
            Placement::Pinned | Placement::Kept => true,
            Placement::Regular => false,
            Placement::Folder(fid) => {
                self.space(space).and_then(|s| s.folder(fid)).is_some_and(|f| f.section == Section::Kept)
            }
        };
        tab.space = space;
        Self::apply_tab_kind(&mut tab, target_preserved);
        let id = tab.id;
        self.tabs.insert(id, tab);
        let s = self.space_mut(space).expect("checked");
        let list = s.list_for_mut(actual_target).expect("checked");
        let pos = index.min(list.len());
        list.insert(pos, id);
        Ok(())
    }

    /// Reopens a kept/pinned tab whose running page was closed (for targeted Undo).
    pub fn restore_kept_tab_open(&mut self, id: TabId, prev_url: String, prev_title: String) -> Result<(), Refused> {
        let tab = self.tabs.get_mut(&id).ok_or(Refused::NoSuchTab)?;
        tab.open = true;
        tab.url = prev_url;
        tab.title = prev_title;
        Ok(())
    }

    /// Restores a previously active split in `space` if both tabs are still present, open, and unsplit.
    pub fn restore_split(&mut self, space: SpaceId, split: Split) -> Result<(), Refused> {
        if split.a == split.b || !(Split::MIN..=Split::MAX).contains(&split.share) {
            return Err(Refused::SameTab);
        }
        let open_ok = self.is_tab_open(split.a) && self.is_tab_open(split.b);
        if !open_ok {
            return Err(Refused::AlreadyClosed);
        }
        let s = self.space_mut(space).ok_or(Refused::NoSuchSpace)?;
        if !s.contains(split.a) || !s.contains(split.b) {
            return Err(Refused::OtherSpace);
        }
        if s.split_of(split.a).is_some() || s.split_of(split.b).is_some() {
            return Err(Refused::AlreadySplit);
        }
        s.splits.push(split);
        Ok(())
    }

    pub fn pin(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space(space).expect("invariant");
        if s.pinned.contains(&id) {
            return Err(Refused::AlreadyPinned);
        }
        let end = s.pinned.len();
        self.place_tab_at(id, space, Placement::Pinned, end)
    }

    pub fn unpin(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space(space).expect("invariant");
        if !s.pinned.contains(&id) {
            return Err(Refused::NotPinned);
        }
        self.place_tab_at(id, space, Placement::Regular, 0)
    }

    /// Keeps `id` as a loose preserved link in its space.
    pub fn keep_tab(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space(space).expect("invariant");
        if s.kept.contains(&id) {
            return Err(Refused::AlreadyKept);
        }
        let end = s.kept.len();
        self.place_tab_at(id, space, Placement::Kept, end)
    }

    /// Releases a pinned or kept tab back to regular tabs (opening it if closed).
    pub fn release_tab(&mut self, id: TabId) -> Result<(), Refused> {
        let space = self.tabs.get(&id).ok_or(Refused::NoSuchTab)?.space;
        let s = self.space(space).expect("invariant");
        if !s.is_preserved(id) {
            return Err(Refused::AlreadyRegular);
        }
        self.place_tab_at(id, space, Placement::Regular, 0)
    }

    /// True when `space` already preserves `url` (as a pinned tile, loose kept link, or inside a
    /// kept folder).
    pub fn has_kept_url(&self, space: SpaceId, url: &str) -> bool {
        let Some(sp) = self.space(space) else { return false };
        sp.pinned
            .iter()
            .chain(sp.kept.iter())
            .chain(sp.folders_in(Section::Kept).flat_map(|f| f.tabs.iter()))
            .filter_map(|id| self.tabs.get(id))
            .any(|t| same_page_url(t.original_url(), url) || same_page_url(&t.url, url))
    }

    /// Preserves a URL from outside the sidebar (such as History) as a resting (`open = false`)
    /// kept link in `space`, optionally inside a kept `folder` and at `index`, without switching
    /// the active tab or active space. Deduplicates against existing preserved links in `space`
    /// (moving an existing loose kept link into `folder` if dropped onto a kept folder).
    pub fn add_kept_link(
        &mut self,
        space: SpaceId,
        url: &str,
        title: &str,
        folder: Option<FolderId>,
        index: Option<usize>,
    ) -> Result<TabId, Refused> {
        let (existing, target_len) = {
            let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
            if let Some(fid) = folder {
                let f = s.folder(fid).ok_or(Refused::NoSuchFolder)?;
                if f.section != Section::Kept {
                    return Err(Refused::NotPreserved);
                }
            }
            let existing = s
                .pinned
                .iter()
                .chain(s.kept.iter())
                .chain(s.folders_in(Section::Kept).flat_map(|f| f.tabs.iter()))
                .copied()
                .find(|id| {
                    self.tabs
                        .get(id)
                        .is_some_and(|t| same_page_url(t.original_url(), url) || same_page_url(&t.url, url))
                });
            let len = match folder {
                Some(fid) => s.folder(fid).expect("checked").tabs.len(),
                None => s.kept.len(),
            };
            (existing, len)
        };
        if let Some(id) = existing {
            if let Some(fid) = folder {
                let in_folder = self.space(space).and_then(|s| s.folder(fid)).is_some_and(|f| f.tabs.contains(&id));
                if !in_folder {
                    let pos = index.unwrap_or(target_len).min(target_len);
                    self.place_tab_at(id, space, Placement::Folder(fid), pos)?;
                } else if let Some(f) = self.space_mut(space).and_then(|s| s.folder_mut(fid)) {
                    f.open = true;
                }
            }
            return Ok(id);
        }
        let id = TabId(self.fresh());
        let clean_title = title.trim();
        let tab = Tab {
            id,
            space,
            url: url.into(),
            title: clean_title.into(),
            loading: false,
            last_active: 0,
            open: false,
            saved_url: Some(url.into()),
            saved_title: (!clean_title.is_empty()).then(|| clean_title.into()),
        };
        self.tabs.insert(id, tab);
        let s = self.space_mut(space).expect("checked");
        match folder {
            Some(fid) => {
                let f = s.folder_mut(fid).expect("checked");
                f.open = true;
                let pos = index.unwrap_or(f.tabs.len()).min(f.tabs.len());
                f.tabs.insert(pos, id);
            }
            None => {
                let pos = index.unwrap_or(s.kept.len()).min(s.kept.len());
                s.kept.insert(pos, id);
            }
        }
        Ok(id)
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

    /// Shows `other` beside `base`, on `side` of it, and makes `other` active. Either tab leaves
    /// the split it was in. Closed preserved tabs are opened when split.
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
        if let Some(t) = self.tabs.get_mut(&base) {
            t.open = true;
        }
        let other_tab = self.tabs.get_mut(&other).expect("present");
        other_tab.open = true;
        other_tab.last_active = now;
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
        let new_tab = self.tabs.get_mut(&new).expect("present");
        new_tab.open = true;
        new_tab.last_active = now;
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
        let id = self.new_space_background(name);
        self.active_space = id;
        id
    }

    /// Creates a new normal space without switching `active_space` away from the current space.
    pub fn new_space_background(&mut self, name: &str) -> SpaceId {
        let id = SpaceId(self.fresh());
        // The private space takes no colour of the palette: a space made during it gets the
        // next one.
        let hue = self.spaces.iter().filter(|s| !s.private).count();
        // Before the private space, which stays last in the spaces bar.
        let at = self.spaces.iter().position(|s| s.private).unwrap_or(self.spaces.len());
        self.spaces.insert(
            at,
            Space {
                id,
                name: name.into(),
                hue,
                color: None,
                pinned: vec![],
                kept: vec![],
                folders: vec![],
                tabs: vec![],
                active: None,
                private: false,
                splits: vec![],
            },
        );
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
        self.spaces.push(Space {
            id,
            name: name.into(),
            hue,
            color: None,
            pinned: vec![],
            kept: vec![],
            folders: vec![],
            tabs: vec![],
            active: None,
            private: true,
            splits: vec![],
        });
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

    /// Normalizes a Space name (trims whitespace, rejects empty names, caps to [`MAX_SPACE_NAME`]).
    pub fn normalize_space_name(name: &str) -> Result<String, Refused> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(Refused::EmptySpaceName);
        }
        let capped: String = trimmed.chars().take(MAX_SPACE_NAME).collect();
        let clean = capped.trim().to_string();
        if clean.is_empty() {
            return Err(Refused::EmptySpaceName);
        }
        Ok(clean)
    }

    pub fn rename_space(&mut self, id: SpaceId, name: &str) -> Result<(), Refused> {
        let sp = self.space_mut(id).ok_or(Refused::NoSuchSpace)?;
        if sp.private {
            return Err(Refused::AcrossPrivate);
        }
        sp.name = Self::normalize_space_name(name)?;
        Ok(())
    }

    /// Current ordering of active non-private space identities.
    pub fn normal_space_order(&self) -> Vec<SpaceId> {
        self.spaces.iter().filter(|s| !s.private).map(|s| s.id).collect()
    }

    /// Reorders a normal space to `target_index` among active normal spaces without changing
    /// `active_space`, any tab, colour, id, archived spaces, or the trailing Private space.
    /// Returns `Ok(true)` if the order changed, `Ok(false)` if already at `target_index`.
    pub fn reorder_space(&mut self, id: SpaceId, target_index: usize) -> Result<bool, Refused> {
        let from = self.spaces.iter().position(|s| s.id == id).ok_or(Refused::NoSuchSpace)?;
        if self.spaces[from].private {
            return Err(Refused::AcrossPrivate);
        }
        let normal = self.normal_space_count();
        if normal <= 1 {
            return Ok(false);
        }
        let to = target_index.min(normal - 1);
        if from == to {
            return Ok(false);
        }
        let sp = self.spaces.remove(from);
        self.spaces.insert(to, sp);
        Ok(true)
    }

    /// Targeted Undo restore for Space reordering: puts still-existing normal spaces back into
    /// `prev_order` without overwriting unrelated edits (tabs, names, colours, newly added or
    /// archived spaces, active Space, or the trailing Private space).
    /// Returns `true` iff the order changed.
    pub fn restore_space_order(&mut self, prev_order: &[SpaceId]) -> bool {
        let before = self.normal_space_order();
        let mut normal: Vec<Space> = Vec::with_capacity(self.spaces.len());
        let mut private: Vec<Space> = Vec::new();
        for sp in self.spaces.drain(..) {
            if sp.private {
                private.push(sp);
            } else {
                normal.push(sp);
            }
        }
        let mut reordered = Vec::with_capacity(normal.len());
        for &id in prev_order {
            if let Some(pos) = normal.iter().position(|sp| sp.id == id) {
                reordered.push(normal.remove(pos));
            }
        }
        // Keep any newly created or restored normal spaces after the restored ordering.
        reordered.extend(normal);
        let after: Vec<SpaceId> = reordered.iter().map(|s| s.id).collect();
        self.spaces = reordered;
        self.spaces.extend(private);
        before != after
    }

    /// Number of active non-private spaces.
    pub fn normal_space_count(&self) -> usize {
        self.spaces.iter().filter(|s| !s.private).count()
    }

    /// True when at least two active normal spaces exist so archiving one leaves a normal space active.
    pub fn can_archive_normal(&self) -> bool {
        self.normal_space_count() > 1
    }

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
        let mut seen_folders = std::collections::BTreeSet::new();
        for s in &self.spaces {
            let mut folder_names = std::collections::BTreeSet::new();
            for f in &s.folders {
                if !seen_folders.insert(f.id) {
                    bad.push(format!("folder {:?} listed twice", f.id));
                }
                if f.name.trim().is_empty() {
                    bad.push(format!("folder {:?} has empty name", f.id));
                }
                if !folder_names.insert(f.name.to_ascii_lowercase()) {
                    bad.push(format!("duplicate folder name {:?} in space {:?}", f.name, s.id));
                }
            }
            for t in s.ordered() {
                if !seen.insert(t) {
                    bad.push(format!("tab {t:?} listed twice"));
                }
                match self.tabs.get(&t) {
                    None => bad.push(format!("tab {t:?} listed but not stored")),
                    Some(tab) => {
                        if tab.space != s.id {
                            bad.push(format!("tab {t:?} in {:?} says {:?}", s.id, tab.space));
                        }
                        if s.is_preserved(t) {
                            if tab.saved_url.is_none() {
                                bad.push(format!("preserved tab {t:?} missing saved_url"));
                            }
                        } else {
                            if tab.saved_url.is_some() {
                                bad.push(format!("regular tab {t:?} has saved_url"));
                            }
                            if !tab.open {
                                bad.push(format!("regular tab {t:?} is closed"));
                            }
                        }
                    }
                }
            }
            if let Some(a) = s.active {
                if !s.contains(a) {
                    bad.push(format!("active tab {a:?} not in space {:?}", s.id));
                } else if !self.is_tab_open(a) {
                    bad.push(format!("active tab {a:?} in space {:?} is closed", s.id));
                }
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
                    if !self.is_tab_open(t) {
                        bad.push(format!("split tab {t:?} in space {:?} is closed", s.id));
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
        let mut archive_ids = std::collections::BTreeSet::new();
        for arch in &self.archived {
            if arch.id.0 == 0 {
                bad.push("archived space has zero id".into());
            }
            if !archive_ids.insert(arch.id) {
                bad.push(format!("archived space {:?} listed twice", arch.id));
            }
            if let Some(c) = &arch.color
                && crate::theme::parse_hex(c).is_none()
            {
                bad.push(format!("archived space {:?} has invalid color {c:?}", arch.id));
            }
            let mut fnames = std::collections::BTreeSet::new();
            for f in &arch.folders {
                if f.name.trim().is_empty() {
                    bad.push(format!("archived space {:?} has empty folder name", arch.id));
                }
                if !fnames.insert(f.name.to_ascii_lowercase()) {
                    bad.push(format!("archived space {:?} has duplicate folder name {:?}", arch.id, f.name));
                }
                if f.section == Section::Regular && f.tabs.iter().any(|t| !t.open || t.saved_url.is_some()) {
                    bad.push(format!("archived space {:?} has invalid regular folder tab", arch.id));
                }
            }
            if arch.tabs.iter().any(|t| !t.open || t.saved_url.is_some()) {
                bad.push(format!("archived space {:?} has invalid loose regular tab", arch.id));
            }
            let ordered: Vec<&ArchivedTab> = arch.ordered().collect();
            if let Some(a) = arch.active {
                match ordered.get(a) {
                    None => bad.push(format!("archived space {:?} active index {a} out of range", arch.id)),
                    Some(t) if !t.open => bad.push(format!("archived space {:?} active tab {a} is closed", arch.id)),
                    Some(_) => {}
                }
            }
            let mut paired = std::collections::BTreeSet::new();
            for spl in &arch.splits {
                if spl.a == spl.b {
                    bad.push(format!("archived space {:?} split with itself", arch.id));
                }
                if !(Split::MIN..=Split::MAX).contains(&spl.share) {
                    bad.push(format!("archived space {:?} split share {} out of range", arch.id, spl.share));
                }
                for idx in [spl.a, spl.b] {
                    match ordered.get(idx) {
                        None => bad.push(format!("archived space {:?} split index {idx} out of range", arch.id)),
                        Some(t) if !t.open => bad.push(format!("archived space {:?} split tab {idx} is closed", arch.id)),
                        Some(_) => {}
                    }
                    if !paired.insert(idx) {
                        bad.push(format!("archived space {:?} tab {idx} in two splits", arch.id));
                    }
                }
            }
        }
        bad
    }
}

#[cfg(test)]
mod tests;
