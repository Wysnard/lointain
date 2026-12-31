//! Pure browser migration parsers and merge logic (Chrome, Brave, Arc, Firefox, Safari, Search).
//! Finding the browsers and reading their files is `crates/app/src/migrate.rs`; everything
//! here is deterministic and unit-tested.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::commands::HistoryEntry;
use crate::model::{Browser, JarId, Section, Side, SpaceColor, SpaceId, TabId};

// ---- Browsers, and what comes from one -------------------------------------------------------------

/// Supported browsers for first-run migration on macOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BrowserKind {
    Chrome,
    Brave,
    Arc,
    Firefox,
    Safari,
    Search,
}

impl BrowserKind {
    pub const ALL: [BrowserKind; 6] = [
        BrowserKind::Chrome,
        BrowserKind::Safari,
        BrowserKind::Arc,
        BrowserKind::Brave,
        BrowserKind::Firefox,
        BrowserKind::Search,
    ];

    pub fn id(self) -> &'static str {
        match self {
            BrowserKind::Chrome => "chrome",
            BrowserKind::Brave => "brave",
            BrowserKind::Arc => "arc",
            BrowserKind::Firefox => "firefox",
            BrowserKind::Safari => "safari",
            BrowserKind::Search => "search",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            BrowserKind::Chrome => "Google Chrome",
            BrowserKind::Brave => "Brave",
            BrowserKind::Arc => "Arc",
            BrowserKind::Firefox => "Firefox",
            BrowserKind::Safari => "Safari",
            BrowserKind::Search => "Search Browser",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            BrowserKind::Chrome => "Chrome",
            BrowserKind::Brave => "Brave",
            BrowserKind::Arc => "Arc",
            BrowserKind::Firefox => "Firefox",
            BrowserKind::Safari => "Safari",
            BrowserKind::Search => "Search Browser",
        }
    }

    /// What an import brings from it, as a person of that browser names it.
    pub fn brings(self) -> &'static str {
        match self {
            BrowserKind::Arc => "Spaces, favorites, folders, tabs, splits and history",
            BrowserKind::Chrome | BrowserKind::Brave => "Profiles, bookmarks, tab groups, open tabs and history",
            BrowserKind::Firefox => "Bookmarks, containers, tab groups, open tabs and history",
            BrowserKind::Safari => "Favorites, bookmarks, Reading List and history",
            BrowserKind::Search => "Pins, folders, open and closed tabs, Spaces, history",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedBookmark {
    pub title: String,
    pub url: String,
    pub folder: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedHistory {
    pub url: String,
    pub title: String,
    pub visits: u32,
    pub last: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedTab {
    pub title: String,
    pub url: String,
}

/// Open tabs that were grouped: a regular folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedGroup {
    pub name: String,
    pub colour: Option<SpaceColor>,
    pub tabs: Vec<ImportedTab>,
}

/// Two pages shown at once, by their addresses: `a` on the left, or on top when `stacked`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedSplit {
    pub a: String,
    pub b: String,
    pub stacked: bool,
}

/// What goes into one Space, each part under the Lointain feature that does the same.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportedSpace {
    /// What it was there, for [`Origins`]: a profile, a Space or a container. Empty when it has none.
    pub source: String,
    /// Empty for the Space the person imports into.
    pub name: String,
    pub colour: Option<SpaceColor>,
    /// Sites pinned in the other browser (Arc's favorites, pinned tabs): pins.
    pub pins: Vec<ImportedBookmark>,
    /// Links always in sight there (Arc's pinned tabs, the bookmarks bar): loose kept links.
    pub kept: Vec<ImportedBookmark>,
    /// Bookmarks by folder: kept folders. One with no folder goes in "Bookmarks".
    pub bookmarks: Vec<ImportedBookmark>,
    /// Groups of open tabs: regular folders.
    pub groups: Vec<ImportedGroup>,
    /// The other open tabs: tabs.
    pub tabs: Vec<ImportedTab>,
    /// Pages of the lists above that were shown side by side: splits.
    pub splits: Vec<ImportedSplit>,
    /// Pins and bookmarks that are no web pages.
    pub left_out: usize,
}

impl ImportedSpace {
    pub fn is_empty(&self) -> bool {
        self.pins.is_empty() && self.kept.is_empty() && self.bookmarks.is_empty() && self.groups.is_empty() && self.tabs.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportBundle {
    /// What goes into the Space the person imports into.
    pub home: ImportedSpace,
    /// What had a place of its own there (an Arc or Search Browser Space, another Chrome profile, a
    /// Firefox container) and gets a Space.
    pub spaces: Vec<ImportedSpace>,
    pub history: Vec<ImportedHistory>,
    /// Bookmarks the browser had out of sight, beside its Spaces: into the first of them, or where they
    /// went before.
    pub old: Vec<ImportedBookmark>,
    /// Tabs the browser had put away, saved in a permanent kept folder (`archive_name`).
    pub archive: Vec<ImportedTab>,
    pub archive_name: &'static str,
    /// What the browser has but could not be read: "pins", "bookmarks", "history", "tabs", "archive".
    pub unread: Vec<&'static str>,
    /// Bookmarks that are no web pages ([`not_web`]).
    pub left_out: usize,
    /// What the browser has only in a form no other app can read, such as "open tabs".
    pub locked: Vec<&'static str>,
    /// Bring what the person removed here since, too.
    pub again: bool,
    /// Whether links that are kept in another Space already come: when nobody says, not if they look
    /// like an earlier import ([`Elsewhere`]).
    pub copies: Option<bool>,
    /// The first of `spaces` is [`ImportBundle::home_apart`], beside the Space imported into.
    pub apart: bool,
}

/// What came from each profile, Space and container of another browser, and into which Space, so that
/// the next import brings only what is new there. Kept in `imports.json`. A Space is known by its
/// cookie jar, which is never given to another, and so under any name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Origins {
    /// Where everything of a source went, by the cookie jar of the Space. Only a move in says so.
    spaces: BTreeMap<String, u64>,
    /// Each thing that came from a source ([`thing`]), wherever it is now.
    brought: BTreeMap<String, BTreeSet<u64>>,
    /// The last visit that came from each browser's own profile.
    visits: BTreeMap<String, u64>,
}

impl Origins {
    /// The Space `source` went to, while there is one.
    pub fn space(&self, b: &Browser, source: &str) -> Option<SpaceId> {
        let jar = JarId(*self.spaces.get(source)?);
        b.spaces.iter().find(|sp| !sp.private && sp.jar == jar).map(|sp| sp.id)
    }

    /// A Space was signed out of everything, which gave it a new jar. False when none came to it.
    pub fn jar_renewed(&mut self, old: JarId, new: JarId) -> bool {
        let mut any = false;
        for jar in self.spaces.values_mut().filter(|jar| **jar == old.0) {
            (*jar, any) = (new.0, true);
        }
        any
    }

    /// The last visit that came with `source` before.
    pub fn last_visit(&self, source: &str) -> u64 {
        self.visits.get(source).copied().unwrap_or(0)
    }

    pub fn visited(&mut self, source: &str, last: u64) {
        self.visits.insert(source.to_string(), last.max(self.last_visit(source)));
    }

    /// Notes that the person brought some links of a browser by themselves, from one list of all its
    /// Spaces, as Arc has it: which Space each is of is not known.
    pub fn brought_as_list<'a>(&mut self, source: &str, urls: impl IntoIterator<Item = &'a str>) {
        self.brought_by_hand(&as_list(source), urls);
    }

    /// Notes that the person brought some bookmarks of `source` by themselves.
    pub fn brought_by_hand<'a>(&mut self, source: &str, urls: impl IntoIterator<Item = &'a str>) {
        self.brought.entry(source.to_string()).or_default().extend(urls.into_iter().map(|url| thing(Kind::Link, url)));
    }

    /// Notes everything that came with `from`; not what `stayed` out, which can still be asked for.
    fn note(&mut self, from: &ImportedSpace, stayed: &HashSet<String>) {
        if from.source.is_empty() {
            return;
        }
        let links = from.kept.iter().chain(&from.bookmarks).filter(|l| !stayed.contains(&key_of(&l.url))).map(|l| thing(Kind::Link, &l.url));
        let tabs = from.tabs.iter().chain(from.groups.iter().flat_map(|g| &g.tabs)).map(|t| thing(Kind::Tab, &t.url));
        let all = from.pins.iter().map(|p| thing(Kind::Pin, &p.url)).chain(links).chain(tabs);
        self.brought.entry(from.source.clone()).or_default().extend(all);
    }

    /// Notes that all of `source` went to `space`.
    fn went(&mut self, b: &Browser, source: &str, space: SpaceId) {
        if let Some(sp) = b.space(space).filter(|_| !source.is_empty()) {
            self.spaces.insert(source.to_string(), sp.jar.0);
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Pin = 1,
    Link,
    Tab,
    Archived,
}

/// A thing that came, as a number: FNV-1a, which stays the same from one version to the next. The same
/// page may come as more than one kind.
fn thing(kind: Kind, url: &str) -> u64 {
    std::iter::once(kind as u8).chain(key_of(url).into_bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

fn as_list(source: &str) -> String {
    format!("{source}/list")
}

/// What is done with something that came from a source before.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Before {
    /// It never did, or its Space is gone and it with it: it comes.
    No,
    /// It is here still, in whichever Space.
    Here,
    /// The person removed it.
    Removed,
}

/// What came from one source before this import, and what of it is here.
struct Brought {
    things: BTreeSet<u64>,
    /// Its Space is still there, so what is missing was removed.
    settled: bool,
    again: bool,
    /// The pages of each Space before this import, and the things other sources brought there: a page
    /// that Studio has of its own is not the one that came with Kitchen.
    spaces: Vec<(std::rc::Rc<HashSet<String>>, HashSet<u64>)>,
}

impl Brought {
    fn all(origins: &Origins, b: &Browser, sources: impl Iterator<Item = String>, again: bool) -> HashMap<String, Brought> {
        let pages = |sp: &crate::model::Space| sp.ordered().filter_map(|id| b.tab(id)).flat_map(|t| [key_of(t.original_url()), key_of(&t.url)]).collect::<HashSet<_>>();
        let spaces: Vec<_> = b.spaces.iter().filter(|sp| !sp.private).map(|sp| (sp.jar.0, std::rc::Rc::new(pages(sp)))).collect();
        sources
            .map(|source| {
                let own = origins.spaces.get(&source);
                let of_others = |jar: u64| -> HashSet<u64> {
                    let others = origins.spaces.iter().filter(|(other, at)| **other != source && **at == jar && own != Some(&jar));
                    others.filter_map(|(other, _)| origins.brought.get(other)).flatten().copied().collect()
                };
                let brought = Brought {
                    things: origins.brought.get(&source).cloned().unwrap_or_default(),
                    settled: origins.space(b, &source).is_some(),
                    again,
                    spaces: spaces.iter().map(|(jar, pages)| (pages.clone(), of_others(*jar))).collect(),
                };
                (source, brought)
            })
            .collect()
    }

    fn before(&self, kind: Kind, url: &str) -> Before {
        // Tabs close and move on all day: that is nothing to bring back.
        let again = self.again && !matches!(kind, Kind::Tab);
        let (id, key) = (thing(kind, url), key_of(url));
        match self.things.contains(&id) {
            false => Before::No,
            true if self.spaces.iter().any(|(pages, of_others)| pages.contains(&key) && !of_others.contains(&id)) => Before::Here,
            true if self.settled && !again => Before::Removed,
            true => Before::No,
        }
    }
}

/// The Space that Lointain 0.8.0 or older made of `from` or put it in, when nothing was noted: the one
/// that keeps more than half of its pins and links. Of the same name if `from` has one, else with
/// more than a site or two. Never one that is noted as another source's.
pub fn space_like(b: &Browser, from: &ImportedSpace, origins: &Origins) -> Option<SpaceId> {
    let all: HashSet<String> = from.pins.iter().chain(&from.kept).chain(&from.bookmarks).map(|l| key_of(&l.url)).collect();
    let noted = |sp: &&crate::model::Space| origins.spaces.values().any(|jar| *jar == sp.jar.0);
    let spaces = b.spaces.iter().filter(|sp| !sp.private && !noted(sp) && (from.name.is_empty() || sp.name.eq_ignore_ascii_case(from.name.trim())));
    let same = spaces.map(|sp| (crate::bookmark_import::kept_keys(b, sp.id).intersection(&all).count(), sp.id)).max_by_key(|(n, _)| *n);
    same.filter(|(n, _)| n * 2 > all.len() && (*n > 2 || !from.name.is_empty())).map(|(_, id)| id)
}

/// Links of a bundle that are kept in another Space than the one they would come to, though no import
/// noted them: the person has the site there too, or brought the bookmarks before imports were noted
/// (0.8.0), or, from Arc, as a flat list of folders.
struct Elsewhere {
    links: HashSet<String>,
    /// Of `links`, those that do not come: from a browser's own bookmarks, and from its Spaces.
    stay: [HashSet<String>; 2],
    spaces: Vec<String>,
}

impl Elsewhere {
    fn of(b: &Browser, space: SpaceId, bundle: &ImportBundle, origins: &Origins, before: &HashMap<String, Brought>) -> Elsewhere {
        let kept: Vec<(SpaceId, HashSet<String>)> = b.spaces.iter().filter(|sp| !sp.private).map(|sp| (sp.id, crate::bookmark_import::kept_keys(b, sp.id))).collect();
        let none = BTreeSet::new();
        let by_hand = origins.brought.get(&as_list(&bundle.home.source)).unwrap_or(&none);
        // What another browser brought is no earlier import of this one.
        let of_others: HashSet<u64> = origins.brought.iter().filter(|(source, _)| !before.contains_key(*source)).flat_map(|(_, things)| things).copied().collect();
        let old = ImportedSpace { source: bundle.home.source.clone(), bookmarks: bundle.old.clone(), ..Default::default() };
        // Its own bookmarks are all that Lointain brought before it kept note, but for Search Browser's
        // Spaces ([`space_like`]).
        let own_things = usize::from(bundle.apart);
        let (mut links, mut stay) = (HashSet::new(), [HashSet::new(), HashSet::new()]);
        let (mut all, mut unnoted) = (0usize, HashSet::new());
        let sources = bundle.spaces.iter().enumerate().map(|(i, from)| (from, i < own_things, false));
        for (from, own, here) in sources.chain([(&bundle.home, true, true), (&old, true, false)]) {
            // The Space it goes to: `home` into `space`, any other into its own or a new one.
            let to = if here { Some(space) } else { origins.space(b, &from.source) };
            let things = &before[&from.source].things;
            for link in from.kept.iter().chain(&from.bookmarks).filter(|l| is_importable_url(&l.url)) {
                let (key, id) = (key_of(&link.url), thing(Kind::Link, &link.url));
                let noted_by_hand = by_hand.contains(&id);
                if things.contains(&id) {
                    continue;
                }
                all += usize::from(own);
                if !kept.iter().any(|(space, keys)| Some(*space) != to && keys.contains(&key)) {
                    continue;
                }
                if noted_by_hand {
                    stay[usize::from(!own)].insert(key.clone());
                } else if own && !of_others.contains(&id) {
                    unnoted.insert(key.clone());
                }
                links.insert(key);
            }
        }
        // More than half of them, and more than a site or two: no coincidence.
        if unnoted.len() > 2 && unnoted.len() * 2 > all {
            stay[0].extend(unnoted);
        }
        match bundle.copies {
            Some(true) => stay = Default::default(),
            Some(false) => stay = [links.clone(), links.clone()],
            None => {}
        }
        if stay.iter().any(|s| !s.is_empty()) {
            links = stay[0].union(&stay[1]).cloned().collect();
        }
        let spaces = kept.iter().filter(|(_, keys)| !keys.is_disjoint(&links)).filter_map(|(id, _)| Some(b.space(*id)?.name.clone())).collect();
        Elsewhere { links, stay, spaces }
    }
}

/// More bookmark folders than this and what they come with gets a Space of its own unless the
/// person says otherwise: they would push New tab and the open tabs out of sight.
pub const FOLDERS_IN_SIGHT: usize = 8;

impl ImportBundle {
    /// Gives `home` a Space of its own, called `name`.
    pub fn home_apart(mut self, name: &str) -> Self {
        if !self.home.is_empty() {
            let home = ImportedSpace { name: name.to_string(), ..std::mem::take(&mut self.home) };
            // The archive is still this source's.
            self.home.source = home.source.clone();
            self.spaces.insert(0, home);
            self.apart = true;
        }
        self
    }
}

// ---- What came, and where it went before ---------------------------------------------------------

/// What one Space got.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrived {
    pub space: SpaceId,
    pub name: String,
    /// Its logins start empty: it was made or first used now.
    pub fresh: bool,
    pub pins: usize,
    pub links: usize,
    pub folders: usize,
    pub tabs: usize,
}

/// Summary of what was merged into Lointain from an `ImportBundle`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportSummary {
    /// Each Space that something came to, in the browser's order.
    pub spaces: Vec<Arrived>,
    /// The Space with the folder of what the browser had put away.
    pub archive_space: Option<SpaceId>,
    pub bookmarks_added: usize,
    pub pinned_added: usize,
    pub history_added: usize,
    pub tabs_added: usize,
    pub archived_added: usize,
    pub spaces_added: usize,
    /// Kept folders and regular folders made.
    pub folders_added: usize,
    /// Bookmarks that were kept here before.
    pub already: usize,
    /// Pins, links and archived tabs that came once and were removed here since, and do not come again.
    pub removed: usize,
    /// Links that are kept in another Space already, though no import noted them, and in which.
    pub elsewhere: usize,
    pub elsewhere_in: Vec<String>,
    /// Those stay where they are and do not come.
    pub elsewhere_stay: bool,
    /// Bookmarks that are no web pages.
    pub left_out: usize,
}

impl ImportSummary {
    /// How much came, part by part in Lointain's own words, leaving out what did not.
    pub fn parts(&self) -> Vec<(Part, String)> {
        let count = |n: usize, one: &str, many: &str| format!("{} {}", thousands(n), if n == 1 { one } else { many });
        [
            (Part::Spaces, self.spaces_added, "Space", "Spaces"),
            (Part::Pins, self.pinned_added, "pin", "pins"),
            (Part::Bookmarks, self.bookmarks_added, "kept link", "kept links"),
            (Part::Folders, self.folders_added, "folder", "folders"),
            (Part::Tabs, self.tabs_added, "tab", "tabs"),
            (Part::Archive, self.archived_added, "closed tab", "closed tabs"),
            (Part::History, self.history_added, "page of history", "pages of history"),
        ]
        .into_iter()
        .filter(|p| p.1 > 0)
        .map(|(part, n, one, many)| (part, count(n, one, many)))
        .collect()
    }
}

/// `4,210`.
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// A line of an [`ImportSummary`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Spaces,
    Pins,
    Bookmarks,
    Folders,
    Tabs,
    Archive,
    History,
}

/// True for normal web URLs worth importing (skips internal browser pages, javascript: links,
/// empty hosts, and control/whitespace characters).
pub fn is_importable_url(url: &str) -> bool {
    let u = url.trim();
    if u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let has_http = u.len() > 8 && u.as_bytes()[..8].eq_ignore_ascii_case(b"https://")
        || u.len() > 7 && u.as_bytes()[..7].eq_ignore_ascii_case(b"http://");
    has_http && crate::url::host_str(u).is_some()
}

// ---- Bookmarks of Chrome, Safari and Firefox -------------------------------------------------------

/// A bookmark as it stood in the other browser, whatever its address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedBookmark {
    pub title: String,
    pub url: String,
    /// The folders it is in, outermost first, each path one folder of the browser's
    /// ([`distinct_name`]); for a loose one the name of its list, if it has one.
    pub path: Vec<String>,
    /// Loose on the bookmarks bar.
    pub on_bar: bool,
}

/// More links than this on a bookmarks bar go in a kept folder: loose, they would push the tabs out
/// of sight.
pub const LOOSE_BAR_LINKS: usize = 12;

/// `name`, or `name (2)` when a folder beside it has that name already: two folders never become one.
pub(crate) fn distinct_name(taken: &mut HashSet<String>, name: &str) -> String {
    let name = crate::bookmark_import::clean_folder_label(Some(name));
    let mut n = 1usize;
    loop {
        let candidate = if n == 1 { name.clone() } else { format!("{name} ({n})") };
        if taken.insert(candidate.to_lowercase()) {
            return candidate;
        }
        n += 1;
    }
}

/// `more`, its folders renamed where `there` has one of the same name.
pub fn apart(there: &[ImportedBookmark], more: Vec<ImportedBookmark>) -> Vec<ImportedBookmark> {
    let mut taken: HashSet<String> = there.iter().filter_map(|b| b.folder.as_deref()).map(str::to_lowercase).collect();
    let mut names: HashMap<Option<String>, String> = HashMap::new();
    more.into_iter()
        .map(|b| {
            let of = b.folder.clone();
            let name = names.entry(b.folder).or_insert_with(|| free_label(&mut taken, of.as_deref().unwrap_or("Bookmarks")));
            ImportedBookmark { folder: Some(name.clone()), ..b }
        })
        .collect()
}

/// `label` cut to a folder's length, and numbered within it when it is taken.
fn free_label(taken: &mut HashSet<String>, label: &str) -> String {
    let max = crate::model::MAX_FOLDER_NAME;
    let mut n = 1usize;
    loop {
        let suffix = if n == 1 { String::new() } else { format!(" ({n})") };
        // The folder's own name stays whole: what is cut and numbered is its parents'.
        let (cut, whole) = label.rsplit_once(" / ").map_or((label, String::new()), |(parents, own)| (parents, format!(" / {own}")));
        let room = max.saturating_sub(suffix.chars().count() + whole.chars().count());
        let (cut, whole) = if n == 1 || room < 2 { (label, String::new()) } else { (cut, whole) };
        let head: String = cut.chars().take(max.saturating_sub(suffix.chars().count() + whole.chars().count())).collect();
        let candidate = format!("{}{suffix}{whole}", head.trim_end());
        if taken.insert(candidate.to_lowercase()) {
            return candidate;
        }
        n += 1;
    }
}

/// How many cannot come: Lointain opens web pages only, not bookmarklets, files or a browser's own pages.
pub fn not_web(all: &[PlacedBookmark]) -> usize {
    all.iter().filter(|b| !is_importable_url(&b.url)).count()
}

/// Every bookmark that is a web page, under its folder's name.
pub fn by_folder(all: Vec<PlacedBookmark>) -> Vec<ImportedBookmark> {
    label_folders(all.into_iter().filter(|b| is_importable_url(&b.url)).map(|b| (b.title, b.url, b.path)).collect())
}

/// Bookmarks as Lointain keeps them: what was loose on the bar, in sight all the time, as loose kept
/// links, and the rest by folder.
pub fn keep_bookmarks(mut all: Vec<PlacedBookmark>) -> (Vec<ImportedBookmark>, Vec<ImportedBookmark>) {
    all.retain(|b| is_importable_url(&b.url));
    if all.iter().filter(|b| b.on_bar).count() > LOOSE_BAR_LINKS {
        return (vec![], by_folder(all));
    }
    let (bar, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|b| b.on_bar);
    (bar.into_iter().map(|b| ImportedBookmark { title: b.title, url: b.url, folder: None }).collect(), by_folder(rest))
}

/// Parses a Chromium `Bookmarks` JSON file (Chrome, Brave, Arc), each bookmark under its folder.
pub fn parse_chromium_bookmarks(src: &str) -> Result<Vec<ImportedBookmark>, String> {
    place_chromium_bookmarks(src).map(by_folder)
}

/// Parses a Chromium `Bookmarks` JSON file (Chrome, Brave, Arc).
pub fn place_chromium_bookmarks(src: &str) -> Result<Vec<PlacedBookmark>, String> {
    match place_chromium_files(&[src.to_string()]) {
        (_, Some(e)) => Err(e),
        (placed, None) => Ok(placed),
    }
}

/// The same for the files of one profile, which Chrome shows as one: the bookmarks of the account
/// that is signed in (`AccountBookmarks`) and those of this Mac (`Bookmarks`). With what is wrong
/// with one that could not be read; the other comes all the same.
pub fn place_chromium_files(files: &[String]) -> (Vec<PlacedBookmark>, Option<String>) {
    let mut trouble = None;
    let files: Vec<Value> = files
        .iter()
        .filter_map(|src| serde_json::from_str(src).map_err(|e| trouble = Some(format!("Invalid Chromium bookmarks JSON: {e}"))).ok())
        .collect();
    let mut out = Vec::new();
    let roots = || files.iter().filter_map(|root| root.get("roots")?.as_object()).flatten();
    let named = |n: &Value| n.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
    // The folders of every list stand side by side here, and beside the lists' own names.
    let mut names = roots().map(|(_, n)| named(n).to_lowercase()).collect();
    for (key, node) in roots() {
        walk_chromium_node(node, &mut Vec::new(), &mut names, key == "bookmark_bar", &mut out);
        name_loose(&mut out, &named(node));
    }
    (out, trouble)
}

/// Gives the loose bookmarks that have none yet the name of the list they were in.
fn name_loose(out: &mut [PlacedBookmark], list: &str) {
    if !list.is_empty() {
        out.iter_mut().filter(|b| b.path.is_empty()).for_each(|b| b.path.push(list.to_string()));
    }
}

/// Walks the children of `node`, a list of bookmarks or a folder already in `path`; `names` are
/// those of the folders beside its children.
fn walk_chromium_node(node: &Value, path: &mut Vec<String>, names: &mut HashSet<String>, bar: bool, out: &mut Vec<PlacedBookmark>) {
    let title = |n: &Value| n.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if node.get("type").and_then(Value::as_str) == Some("url") {
        if let Some(url) = node.get("url").and_then(Value::as_str)
            && !url.trim().is_empty()
        {
            out.push(PlacedBookmark { title: title(node), url: url.trim().to_string(), path: path.clone(), on_bar: bar && path.is_empty() });
        }
        return;
    }
    for child in node.get("children").and_then(Value::as_array).into_iter().flatten() {
        let name = title(child);
        let folder = child.get("children").is_some() && !name.is_empty();
        if folder {
            path.push(distinct_name(names, &name));
            walk_chromium_node(child, path, &mut HashSet::new(), bar, out);
            path.pop();
        } else {
            walk_chromium_node(child, path, names, bar, out);
        }
    }
}

/// Parses Safari's `Bookmarks.plist` after conversion to JSON (`migrate::plist_json`), each
/// bookmark under its folder.
pub fn parse_safari_bookmarks_json(src: &str) -> Result<Vec<ImportedBookmark>, String> {
    place_safari_bookmarks(src).map(by_folder)
}

/// Parses Safari's `Bookmarks.plist` after conversion to JSON.
pub fn place_safari_bookmarks(src: &str) -> Result<Vec<PlacedBookmark>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Safari bookmarks JSON: {e}"))?;
    let mut out = Vec::new();
    let mut names: HashSet<String> = ["favorites", "bookmarks menu", "reading list"].map(String::from).into();
    for list in root.get("Children").and_then(Value::as_array).into_iter().flatten() {
        // Safari's own lists have names nobody sees.
        let (name, own) = match list.get("Title").and_then(Value::as_str).unwrap_or("").trim() {
            "BookmarksBar" => ("Favorites", true),
            "BookmarksMenu" => ("Bookmarks Menu", true),
            "com.apple.ReadingList" => ("Reading List", true),
            other => (other, false),
        };
        if own || name.is_empty() {
            walk_safari_node(list, &mut vec![], &mut names, name == "Favorites" && own, &mut out);
        } else {
            walk_safari_node(list, &mut vec![distinct_name(&mut names, name)], &mut HashSet::new(), false, &mut out);
        }
        if own {
            name_loose(&mut out, name);
        }
    }
    Ok(out)
}

fn walk_safari_node(node: &Value, path: &mut Vec<String>, names: &mut HashSet<String>, bar: bool, out: &mut Vec<PlacedBookmark>) {
    if node.get("WebBookmarkType").and_then(Value::as_str) == Some("WebBookmarkTypeLeaf") {
        if let Some(url) = node.get("URLString").and_then(Value::as_str)
            && !url.trim().is_empty()
        {
            let title = node.pointer("/URIDictionary/title").and_then(Value::as_str).unwrap_or("").trim().to_string();
            out.push(PlacedBookmark { title, url: url.trim().to_string(), path: path.clone(), on_bar: bar && path.is_empty() });
        }
        return;
    }
    for child in node.get("Children").and_then(Value::as_array).into_iter().flatten() {
        let name = child.get("Title").and_then(Value::as_str).unwrap_or("").trim();
        if name.is_empty() {
            walk_safari_node(child, path, names, bar, out);
        } else {
            path.push(distinct_name(names, name));
            walk_safari_node(child, path, &mut HashSet::new(), bar, out);
            path.pop();
        }
    }
}

/// A row of Firefox's `moz_bookmarks`, with the address of its page.
#[derive(Clone, Debug, Default)]
pub struct FirefoxBookmark {
    pub id: i64,
    pub parent: i64,
    pub folder: bool,
    pub title: String,
    pub url: String,
}

/// Puts the rows of `moz_bookmarks`, in the order they are to come, under their folders.
pub fn place_firefox_bookmarks(rows: &[FirefoxBookmark]) -> Vec<PlacedBookmark> {
    let folders: HashMap<i64, &FirefoxBookmark> = rows.iter().filter(|r| r.folder).map(|r| (r.id, r)).collect();
    // Firefox's own lists are the folders right under the root, which has no name and no parent.
    let own = |f: &FirefoxBookmark| folders.get(&f.parent).is_some_and(|root| root.parent == 0 && root.title.is_empty());
    let mut taken: HashMap<i64, HashSet<String>> = HashMap::new();
    let mut names: HashMap<i64, String> = HashMap::new();
    for f in rows.iter().filter(|r| r.folder && !r.title.is_empty() && !own(r)) {
        // The folders of all of Firefox's lists stand side by side here, and beside the lists' names.
        let beside = if folders.get(&f.parent).is_some_and(|p| own(p)) { 0 } else { f.parent };
        let of = taken.entry(beside).or_insert_with(|| {
            if beside == 0 { ["bookmarks toolbar", "bookmarks menu", "other bookmarks", "mobile bookmarks"].map(String::from).into() } else { HashSet::new() }
        });
        names.insert(f.id, distinct_name(of, &f.title));
    }
    let mut out = Vec::new();
    // `place:` is a search Firefox keeps among them.
    for b in rows.iter().filter(|r| !r.folder && !r.url.is_empty() && !r.url.starts_with("place:")) {
        let (mut path, mut list, mut at) = (Vec::new(), "", b.parent);
        // Never more steps than folders: in a broken file two may each be in the other.
        for _ in 0..folders.len() {
            let Some(f) = folders.get(&at) else { break };
            if own(f) {
                list = f.title.as_str();
                break;
            }
            path.extend(names.get(&f.id).cloned());
            at = f.parent;
        }
        // Each tag holds its pages a second time.
        if list == "tags" {
            continue;
        }
        path.reverse();
        let on_bar = list == "toolbar" && path.is_empty();
        if path.is_empty() {
            path.extend(match list {
                "toolbar" => Some("Bookmarks Toolbar".to_string()),
                "menu" => Some("Bookmarks Menu".to_string()),
                "unfiled" => Some("Other Bookmarks".to_string()),
                "mobile" => Some("Mobile Bookmarks".to_string()),
                _ => None,
            });
        }
        out.push(PlacedBookmark { title: b.title.clone(), url: b.url.trim().to_string(), path, on_bar });
    }
    out
}

// ---- Search Browser --------------------------------------------------------------------------------

/// Seconds between the Unix epoch (1970-01-01) and Apple's Core Foundation reference date
/// (2001-01-01), used by SearchBrowser (`Date.timeIntervalSinceReferenceDate`) and Safari.
const APPLE_EPOCH_OFFSET: f64 = 978_307_200.0;

/// How many pages of history are brought from another browser, the last visited first.
pub const HISTORY_LIMIT: usize = 20_000;

/// Parses SearchBrowser's `bookmarks.json` (an array of bookmark leaves and recursive folders).
/// When two distinct nested folders share the same leaf name (e.g. `Work > Docs` and
/// `Personal > Docs`), both are disambiguated as `"Work / Docs"` and `"Personal / Docs"`.
pub fn parse_search_bookmarks(src: &str) -> Result<Vec<ImportedBookmark>, String> {
    read_search_bookmarks(src).map(|(bookmarks, _)| bookmarks)
}

/// The same, and how many are no web pages.
pub fn read_search_bookmarks(src: &str) -> Result<(Vec<ImportedBookmark>, usize), String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Search bookmarks JSON: {e}"))?;
    let Some(items) = root.as_array() else {
        return Err("Invalid Search bookmarks JSON: expected an array".into());
    };
    let mut raw: Vec<(String, String, Vec<String>)> = Vec::new();
    let (mut path, mut names) = (Vec::new(), HashSet::new());
    for item in items {
        walk_search_bookmark(item, &mut path, &mut names, &mut raw);
    }
    let all = raw.len();
    raw.retain(|(_, url, _)| is_importable_url(url));
    let left_out = all - raw.len();
    Ok((label_folders(raw), left_out))
}

/// Names the folder of each `(title, url, folders)`. Lointain's folders hold no folders, so a nested
/// one goes by its own name, and by its parents' too when another has the same.
pub(crate) fn label_folders(raw: Vec<(String, String, Vec<String>)>) -> Vec<ImportedBookmark> {
    // Build a unique display label for each distinct folder path, climbing ancestors when
    // leaf names collide and preserving the leaf's own name within `MAX_FOLDER_NAME`.
    let distinct_paths: std::collections::BTreeSet<Vec<String>> = raw
        .iter()
        .filter(|(_, _, p)| !p.is_empty())
        .map(|(_, _, p)| p.clone())
        .collect();
    let mut path_labels: HashMap<Vec<String>, String> = HashMap::new();
    let mut depth_for: HashMap<Vec<String>, usize> =
        distinct_paths.iter().map(|p| (p.clone(), 1usize)).collect();
    // Increase suffix depth until all distinct paths have distinct case-insensitive labels (or reach full depth).
    loop {
        let mut by_label: HashMap<String, Vec<Vec<String>>> = HashMap::new();
        for p in &distinct_paths {
            let d = depth_for[p].min(p.len());
            let label = format_disambiguated_folder(&p[p.len() - d..]);
            by_label.entry(label.to_ascii_lowercase()).or_default().push(p.clone());
        }
        let mut grew = false;
        for group in by_label.values() {
            if group.len() > 1 {
                for p in group {
                    let cur = depth_for[p];
                    if cur < p.len() {
                        depth_for.insert(p.clone(), cur + 1);
                        grew = true;
                    }
                }
            }
        }
        if !grew {
            // What still has another's name, such as two that differ only past a folder's length, is
            // numbered. "Bookmarks" is where those with no folder go.
            let mut taken: HashSet<String> = HashSet::new();
            if raw.iter().any(|(_, _, p)| p.is_empty()) {
                taken.insert("bookmarks".into());
            }
            for p in &distinct_paths {
                let d = depth_for[p].min(p.len());
                path_labels.insert(p.clone(), free_label(&mut taken, &format_disambiguated_folder(&p[p.len() - d..])));
            }
            break;
        }
    }
    raw.into_iter()
        .map(|(title, url, p)| {
            let folder = if p.is_empty() { None } else { path_labels.get(&p).cloned() };
            ImportedBookmark { title, url, folder }
        })
        .collect()
}

/// Joins path segments as `"Parent / Leaf"`, shortening ancestor prefixes first if needed so the
/// leaf folder's own name is preserved within `MAX_FOLDER_NAME`.
fn format_disambiguated_folder(segs: &[String]) -> String {
    let joined = segs.join(" / ");
    let max = crate::model::MAX_FOLDER_NAME;
    if joined.chars().count() <= max || segs.len() <= 1 {
        return joined.chars().take(max).collect();
    }
    let leaf = segs.last().unwrap();
    let leaf_len = leaf.chars().count();
    let sep = " / ";
    if leaf_len + sep.len() + 2 >= max {
        return leaf.chars().take(max).collect();
    }
    let budget = max - leaf_len - sep.len();
    let parent_joined = segs[..segs.len() - 1].join(" / ");
    let prefix: String = parent_joined.chars().take(budget.saturating_sub(1)).collect();
    format!("{}…{sep}{leaf}", prefix.trim_end())
}

fn walk_search_bookmark(
    node: &Value,
    path: &mut Vec<String>,
    names: &mut HashSet<String>,
    out: &mut Vec<(String, String, Vec<String>)>,
) {
    if let Some(url) = node.get("url").and_then(Value::as_str)
        && !url.trim().is_empty()
    {
        let title = node.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
        out.push((title, url.trim().to_string(), path.clone()));
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        let name = node
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(n) = name {
            path.push(distinct_name(names, n));
        }
        let mut inside = HashSet::new();
        for child in children {
            walk_search_bookmark(child, path, if name.is_some() { &mut inside } else { names }, out);
        }
        if name.is_some() {
            path.pop();
        }
    }
}

/// Parses SearchBrowser's `pins.json` (`{ "<space-id>": [{ "home": "...", "title": "..." }] }`),
/// preserving per-space grouping in deterministic space-key order.
pub fn parse_search_pins_by_space(src: &str) -> Result<Vec<(String, Vec<ImportedBookmark>)>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Search pins JSON: {e}"))?;
    let Some(spaces) = root.as_object() else {
        return Err("Invalid Search pins JSON: expected an object".into());
    };
    let mut keys: Vec<&String> = spaces.keys().collect();
    keys.sort();
    let mut groups = Vec::new();
    for key in keys {
        let Some(pins) = spaces.get(key).and_then(Value::as_array) else {
            continue;
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for pin in pins {
            let url = pin.get("home").and_then(Value::as_str).or_else(|| pin.get("url").and_then(Value::as_str));
            if let Some(url) = url
                && is_importable_url(url)
            {
                let trimmed = url.trim().to_string();
                if seen.insert(trimmed.clone()) {
                    let title = pin.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
                    out.push(ImportedBookmark {
                        title,
                        url: trimmed,
                        folder: Some("Pinned".to_string()),
                    });
                }
            }
        }
        groups.push((key.clone(), out));
    }
    Ok(groups)
}

/// Parses SearchBrowser's `pins.json` (`{ "<space-id>": [{ "home": "...", "title": "..." }] }`).
/// Returned bookmarks are placed in the `"Pinned"` folder and deduplicated by URL in deterministic
/// space-key order.
pub fn parse_search_pins(src: &str) -> Result<Vec<ImportedBookmark>, String> {
    let groups = parse_search_pins_by_space(src)?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (_, pins) in groups {
        for pin in pins {
            if seen.insert(pin.url.clone()) {
                out.push(pin);
            }
        }
    }
    Ok(out)
}

/// Parses SearchBrowser's `session.json` (`{ "tabs": [{ "url": "...", "title": "...", "pinID": "..." }] }`).
/// Skips pinned tabs (which come from `pins.json`), filters to valid web URLs, and deduplicates by URL.
pub fn parse_search_session_tabs(src: &str) -> Result<Vec<ImportedTab>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Search session JSON: {e}"))?;
    let Some(obj) = root.as_object() else {
        return Err("Invalid Search session JSON: expected an object".into());
    };
    let Some(tabs) = obj.get("tabs").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for tab in tabs {
        let is_pinned = tab
            .get("pinID")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
            || tab
                .get("pin")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
        if is_pinned {
            continue;
        }
        let Some(url) = tab.get("url").and_then(Value::as_str) else {
            continue;
        };
        if !is_importable_url(url) {
            continue;
        }
        let trimmed = url.trim().to_string();
        if seen.insert(trimmed.clone()) {
            let title = tab.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
            out.push(ImportedTab { title, url: trimmed });
        }
    }
    Ok(out)
}

/// Parses SearchBrowser's `archive.json` (`[{ "url": "...", "title": "...", "closed": "..." }]`).
/// Filters to valid web URLs and deduplicates by URL.
pub fn parse_search_archive(src: &str) -> Result<Vec<ImportedTab>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Search archive JSON: {e}"))?;
    let Some(items) = root.as_array() else {
        return Err("Invalid Search archive JSON: expected an array".into());
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in items {
        let Some(url) = item.get("url").and_then(Value::as_str) else {
            continue;
        };
        if !is_importable_url(url) {
            continue;
        }
        let trimmed = url.trim().to_string();
        if seen.insert(trimmed.clone()) {
            let title = item.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
            out.push(ImportedTab { title, url: trimmed });
        }
    }
    Ok(out)
}

/// Parses SearchBrowser's `spaces.json` (JSON array of `{ "id": "...", "name": "...", "colour": 0 }`).
/// Returns `(id, name, colour)` tuples.
pub fn parse_search_spaces_json(src: &str) -> Result<Vec<(String, String, Option<usize>)>, String> {
    let arr: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Search spaces JSON: {e}"))?;
    let Some(items) = arr.as_array() else {
        return Err("Invalid Search spaces JSON: expected an array".into());
    };
    let mut out = Vec::new();
    for item in items {
        let Some(id) = item.get("id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let name = item.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let colour = item.get("colour").and_then(Value::as_u64).map(|c| c as usize);
        out.push((id.to_string(), name, colour));
    }
    Ok(out)
}

/// Parses SearchBrowser's `icloud.json` `values.spaces` (base64-encoded JSON array of
/// `{ "id": "...", "name": "...", "colour": 0 }`). Returns `(id, name, colour)` tuples.
pub fn parse_search_spaces(icloud_src: &str) -> Result<Vec<(String, String, Option<usize>)>, String> {
    let root: Value = serde_json::from_str(icloud_src).map_err(|e| format!("Invalid Search icloud JSON: {e}"))?;
    let Some(raw) = root.get("values").and_then(|v| v.get("spaces")).and_then(Value::as_str) else {
        return Ok(Vec::new());
    };
    let decoded = decode_base64(raw).ok_or_else(|| "Invalid base64 in Search icloud spaces".to_string())?;
    let text = String::from_utf8(decoded).map_err(|_| "Non-UTF-8 Search icloud spaces".to_string())?;
    parse_search_spaces_json(&text)
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity(input.len() * 3 / 4);
    let mut val = 0u32;
    let mut bits = 0u32;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let d = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        val = (val << 6) | d as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            buf.push(((val >> bits) & 0xFF) as u8);
        }
    }
    Some(buf)
}

/// Parses SearchBrowser's `history.json` (`[{ "url": "...", "title": "...", "count": 3, "last": 820338481.0 }]`).
/// Converts Apple `CFAbsoluteTime` timestamps (`+ 978_307_200`) to Unix seconds, sorts newest-first,
/// and caps the result at `limit` entries (use `HISTORY_LIMIT` for standard migration).
pub fn parse_search_history(src: &str, limit: usize) -> Result<Vec<ImportedHistory>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Search history JSON: {e}"))?;
    let Some(items) = root.as_array() else {
        return Err("Invalid Search history JSON: expected an array".into());
    };
    let mut out = Vec::new();
    for item in items {
        let Some(url) = item.get("url").and_then(Value::as_str) else {
            continue;
        };
        if !is_importable_url(url) {
            continue;
        }
        let title = item.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let visits = item
            .get("count")
            .and_then(Value::as_u64)
            .map(|c| c.clamp(1, u32::MAX as u64) as u32)
            .unwrap_or(1);
        let last = item
            .get("last")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
            .map(|v| {
                let unix = (v + APPLE_EPOCH_OFFSET).floor();
                if unix > 0.0 && unix < u64::MAX as f64 { unix as u64 } else { 0 }
            })
            .unwrap_or(0);
        out.push(ImportedHistory {
            url: url.trim().to_string(),
            title,
            visits,
            last,
        });
    }
    out.sort_by(|a, b| b.last.cmp(&a.last).then_with(|| b.visits.cmp(&a.visits)).then_with(|| a.url.cmp(&b.url)));
    out.truncate(limit);
    Ok(out)
}

// ---- Putting it in its place -----------------------------------------------------------------------

/// When a page was last visited, for one with no visit to date (as old saves' small counters).
const UNDATED: u64 = 1;

fn key_of(url: &str) -> String {
    crate::bookmark_import::canonical_url_key(url)
}

/// Brings what another browser had into Lointain's, and says which pages to merge into its history
/// (the caller does: `session::merge`, and the database).
///
/// - `home` goes into `space`. Each of `spaces` goes into the Space it went to before (`origins`), else
///   into one of its name that was never used, else into a new one: logins and links of two sources
///   never mix. When all the browser had was in Spaces and `space` was never used, the first of
///   them takes `space` over rather than leaving it empty beside them.
/// - Nothing is opened, and the active Space and tabs stay. Doing it twice adds nothing twice.
/// - Every page brought is returned for history, so it ranks in the `⌘T` command bar at once. A bookmark has
///   no visit to date, so it goes in as an undated page ("Earlier"): in a full history it never
///   pushes out a real visit.
pub fn apply_import(b: &mut Browser, space: SpaceId, bundle: &ImportBundle, origins: &mut Origins) -> (ImportSummary, Vec<HistoryEntry>) {
    let mut summary = ImportSummary { left_out: bundle.left_out + bundle.home.left_out + bundle.spaces.iter().map(|s| s.left_out).sum::<usize>(), ..Default::default() };
    let mut pages = Vec::new();
    let active_space = b.active_space;
    let unused = |b: &Browser, id: SpaceId| b.space(id).is_some_and(|sp| sp.is_empty() && sp.folders.is_empty() && !sp.private);
    let named = |b: &Browser, name: &str| b.spaces.iter().find(|sp| !sp.private && sp.name.eq_ignore_ascii_case(name)).map(|sp| sp.id);

    // What each source brought before, and what is here now: read before anything is added.
    let sources = bundle.spaces.iter().map(|s| s.source.clone()).chain([bundle.home.source.clone(), format!("{}/archive", bundle.home.source)]);
    let before = Brought::all(origins, b, sources, bundle.again);
    let brought = |source: &str| &before[source];
    let elsewhere = Elsewhere::of(b, space, bundle, origins, &before);
    summary.elsewhere = elsewhere.links.len();
    summary.elsewhere_stay = elsewhere.stay.iter().any(|s| !s.is_empty());
    summary.elsewhere_in = elsewhere.spaces.clone();
    let mut claimed: HashSet<SpaceId> = HashSet::new();
    // Only under the name Lointain gave it: one the person named is theirs.
    let mut spare = (bundle.home.is_empty() && !bundle.apart && unused(b, space) && b.space(space).is_some_and(|sp| sp.name == "Personal")).then_some(space);
    if bundle.spaces.iter().any(|s| s.name.trim().eq_ignore_ascii_case("Personal")) {
        spare = None;
    }
    if !bundle.home.is_empty() {
        claimed.insert(space);
        origins.went(b, &bundle.home.source, space);
        fill_space(b, space, &bundle.home, false, brought(&bundle.home.source), &elsewhere.stay[0], &mut summary, &mut pages);
        origins.note(&bundle.home, &elsewhere.stay[0]);
    }
    let mut first = None;
    for (i, from) in bundle.spaces.iter().enumerate() {
        let stay = &elsewhere.stay[usize::from(i > 0 || !bundle.apart)];
        let Ok(name) = Browser::normalize_space_name(&from.name) else { continue };
        let known = origins.space(b, &from.source).or_else(|| space_like(b, from, origins).filter(|id| !claimed.contains(id)));
        let same_name = named(b, &name);
        let mut new = false;
        let fresh = known.is_none();
        let target = if let Some(id) = known {
            id
        } else if let Some(id) = same_name.filter(|id| !claimed.contains(id) && unused(b, *id)) {
            summary.spaces_added += 1;
            id
        } else if let Some(id) = spare.filter(|_| first.is_none() && same_name.is_none()) {
            let _ = b.rename_space(id, &name);
            summary.spaces_added += 1;
            id
        } else {
            let mut n = 1usize;
            let free = loop {
                let candidate = if n == 1 { name.clone() } else { format!("{name} {n}") };
                if named(b, &candidate).is_none() {
                    break candidate;
                }
                n += 1;
            };
            summary.spaces_added += 1;
            new = true;
            b.new_space_background(&free)
        };
        first.get_or_insert(target);
        claimed.insert(target);
        origins.went(b, &from.source, target);
        // A colour the person chose here stays: only one still as Lointain gave it changes.
        let given = match b.normal_space_order().iter().position(|id| *id == target) {
            Some(0) => crate::theme::DEFAULT_SPACE_HUE,
            at => at.unwrap_or_default(),
        };
        let plain = unused(b, target) && b.space(target).is_some_and(|sp| sp.color.is_none() && (new || sp.hue == given));
        if plain && let Some(colour) = &from.colour {
            let _ = b.set_color(target, colour.clone());
        }
        fill_space(b, target, from, fresh, brought(&from.source), stay, &mut summary, &mut pages);
        origins.note(from, stay);
    }
    if !bundle.old.is_empty() {
        let into = origins.space(b, &bundle.home.source).or(first).unwrap_or(space);
        origins.went(b, &bundle.home.source, into);
        let old = ImportedSpace { source: bundle.home.source.clone(), bookmarks: bundle.old.clone(), ..Default::default() };
        fill_space(b, into, &old, false, brought(&old.source), &elsewhere.stay[0], &mut summary, &mut pages);
        origins.note(&old, &elsewhere.stay[0]);
    }

    // What the browser had put away -> a permanent kept folder, so that the shelf's 30 days never
    // delete it silently. Into the one there is, in whichever Space.
    if !bundle.archive.is_empty() {
        let name = if bundle.archive_name.is_empty() { "Archive" } else { bundle.archive_name };
        let there = b.spaces.iter().filter(|sp| !sp.private).find(|sp| sp.folders_in(Section::Kept).any(|f| f.name == name)).map(|sp| sp.id);
        let into = there.or(first.filter(|_| bundle.home.is_empty())).unwrap_or(space);
        let source = format!("{}/archive", bundle.home.source);
        let before = brought(&source);
        let mut links = Vec::new();
        for t in bundle.archive.iter().filter(|t| is_importable_url(&t.url)) {
            match before.before(Kind::Archived, &t.url) {
                Before::No => links.push(ImportedBookmark { title: t.title.clone(), url: t.url.clone(), folder: Some(name.to_string()) }),
                Before::Here => {}
                Before::Removed => summary.removed += 1,
            }
        }
        if !bundle.home.source.is_empty() {
            origins.went(b, &source, into);
            origins.brought.entry(source).or_default().extend(bundle.archive.iter().map(|t| thing(Kind::Archived, &t.url)));
        }
        let preview = crate::bookmark_import::group_bookmarks(links);
        // Compared with that folder only: a page put away may be kept elsewhere too.
        let before = b
            .space(into)
            .into_iter()
            .flat_map(|sp| sp.folders_in(Section::Kept).filter(|f| f.name == name).flat_map(|f| &f.tabs))
            .filter_map(|&id| b.tab(id))
            .map(|t| key_of(t.original_url()))
            .collect();
        if let Ok(outcome) = crate::bookmark_import::merge_folders(b, into, "Import", &preview, &before) {
            summary.archived_added += outcome.links_added;
            summary.archive_space = (outcome.links_added > 0).then_some(into);
        }
    }
    b.active_space = active_space;

    // History entries (preserving visit counts and timestamps).
    for item in &bundle.history {
        if !is_importable_url(&item.url) {
            continue;
        }
        pages.push(HistoryEntry { url: item.url.clone(), title: item.title.clone(), visits: item.visits, last: item.last.max(UNDATED) });
        summary.history_added += 1;
    }

    (summary, pages)
}

/// Adds to `space` what it does not have yet and what did not come `earlier`, and leaves its active tab
/// as it was.
#[allow(clippy::too_many_arguments)]
fn fill_space(
    b: &mut Browser,
    space: SpaceId,
    from: &ImportedSpace,
    fresh: bool,
    earlier: &Brought,
    stays: &HashSet<String>,
    summary: &mut ImportSummary,
    pages: &mut Vec<HistoryEntry>,
) {
    let Some(sp) = b.space(space) else { return };
    let active = sp.active;
    let had = (summary.pinned_added, summary.bookmarks_added, summary.folders_added, summary.tabs_added);
    let keys = |b: &Browser, ids: &mut dyn Iterator<Item = TabId>| -> HashSet<String> {
        // Where it was pinned or kept, and where it has gone since.
        ids.filter_map(|id| b.tab(id)).flat_map(|t| [key_of(t.original_url()), key_of(&t.url)]).collect()
    };
    let mut before = crate::bookmark_import::kept_keys(b, space);
    let here = before.clone();
    let mut removed = 0;
    // Whether this is to come, as far as earlier imports go.
    let mut comes = |kind: Kind, url: &str| match earlier.before(kind, url) {
        Before::No => true,
        Before::Here => false,
        Before::Removed => {
            removed += usize::from(!matches!(kind, Kind::Tab));
            false
        }
    };
    let there = keys(b, &mut sp.ordered());
    // Compared with pins only: a page already kept in a folder can still become a pin.
    let mut pinned = keys(b, &mut sp.pinned.iter().copied());
    let mut open = there.clone();
    let mut note = |title: &str, url: &str| {
        let ok = is_importable_url(url);
        if ok {
            pages.push(HistoryEntry { url: url.to_string(), title: title.to_string(), visits: 1, last: UNDATED });
        }
        ok
    };
    let settle = |b: &mut Browser, id: TabId, title: &str| {
        if let Some(t) = b.tab_mut(id) {
            t.title = title.to_string();
            t.loading = false;
        }
    };

    for pin in &from.pins {
        if note(&pin.title, &pin.url) && comes(Kind::Pin, &pin.url) && pinned.insert(key_of(&pin.url)) {
            open.insert(key_of(&pin.url));
            if let Ok(id) = b.new_tab(space, &pin.url) {
                settle(b, id, &pin.title);
                summary.pinned_added += usize::from(b.pin(id).is_ok());
            }
        }
    }
    let gone_before = removed_links(from, earlier);
    let mut stay = 0;
    for link in from.kept.iter().chain(&from.bookmarks) {
        let key = key_of(&link.url);
        if earlier.before(Kind::Link, &link.url) != Before::No {
            before.insert(key);
        } else if stays.contains(&key) && !here.contains(&key) && is_importable_url(&link.url) {
            before.insert(key);
            stay += 1;
        }
    }
    let mut loose = before.clone();
    for link in &from.kept {
        if !note(&link.title, &link.url) {
            continue;
        }
        if loose.insert(key_of(&link.url)) {
            summary.bookmarks_added += usize::from(b.insert_kept_link(space, &link.url, &link.title, None, None).is_ok());
        } else {
            summary.already += usize::from(before.contains(&key_of(&link.url)));
        }
    }
    let bookmarks: Vec<ImportedBookmark> = from.bookmarks.iter().filter(|bm| note(&bm.title, &bm.url)).cloned().collect();
    let preview = crate::bookmark_import::group_bookmarks(bookmarks);
    if let Ok(outcome) = crate::bookmark_import::merge_folders(b, space, "Import", &preview, &before) {
        summary.bookmarks_added += outcome.links_added;
        summary.already += outcome.duplicates_skipped;
        summary.folders_added += outcome.folders_created;
    }

    // Folders of another import may take more tabs; two of this one never mix.
    let mut free: Vec<_> = b
        .space(space)
        .into_iter()
        .flat_map(|sp| sp.folders_in(Section::Regular).filter(|f| f.owner.is_none()).map(|f| (f.id, f.name.clone())))
        .collect();
    for group in &from.groups {
        let fresh: Vec<&ImportedTab> = group.tabs.iter().filter(|t| note(&t.title, &t.url) && comes(Kind::Tab, &t.url) && open.insert(key_of(&t.url))).collect();
        if fresh.is_empty() {
            continue;
        }
        let (fid, unfolded) = match free.iter().position(|(_, name)| name.eq_ignore_ascii_case(group.name.trim())) {
            Some(i) => {
                let (fid, _) = free.swap_remove(i);
                (fid, b.space(space).and_then(|sp| sp.folder(fid)).is_some_and(|f| f.open))
            }
            None => {
                let name = crate::bookmark_import::unique_import_folder_name(b, space, &crate::bookmark_import::normalize_folder_label(Some(&group.name)));
                let Ok(fid) = b.create_folder(space, &name, Section::Regular, &[]) else { continue };
                let _ = b.set_folder_color(space, fid, group.colour.clone());
                summary.folders_added += 1;
                (fid, false)
            }
        };
        for tab in fresh {
            if let Ok(id) = b.new_tab_in_folder(space, fid, &tab.url) {
                settle(b, id, &tab.title);
                summary.tabs_added += 1;
            }
        }
        let _ = b.set_folder_open(space, fid, unfolded);
    }
    // After the active tab, in their order; not focused.
    for tab in &from.tabs {
        if note(&tab.title, &tab.url)
            && comes(Kind::Tab, &tab.url)
            && open.insert(key_of(&tab.url))
            && let Ok(id) = b.new_tab(space, &tab.url)
        {
            settle(b, id, &tab.title);
            summary.tabs_added += 1;
        }
    }
    for split in &from.splits {
        // Only between tabs that came now: a pair the person has taken apart since stays apart.
        let find = |url: &str| {
            let key = key_of(url);
            let sp = b.space(space).filter(|_| !there.contains(&key))?;
            sp.ordered().find(|&id| b.tab(id).is_some_and(|t| key_of(&t.url) == key) && sp.split_of(id).is_none())
        };
        if let (Some(one), Some(two)) = (find(&split.a), find(&split.b)) {
            let side = if split.stacked { Side::Bottom } else { Side::Right };
            let _ = b.split(one, two, side);
        }
    }
    // Those were passed over with the ones that are here.
    summary.already = summary.already.saturating_sub(gone_before + stay);
    summary.removed += removed + gone_before;
    if let Some(sp) = b.spaces.iter_mut().find(|sp| sp.id == space) {
        sp.active = active;
        let got = Arrived {
            space,
            name: sp.name.clone(),
            fresh,
            pins: summary.pinned_added - had.0,
            links: summary.bookmarks_added - had.1,
            folders: summary.folders_added - had.2,
            tabs: summary.tabs_added - had.3,
        };
        if let Some(a) = summary.spaces.iter_mut().find(|a| a.space == space) {
            (a.pins, a.links, a.folders, a.tabs) = (a.pins + got.pins, a.links + got.links, a.folders + got.folders, a.tabs + got.tabs);
        } else if fresh || got.pins + got.links + got.folders + got.tabs > 0 {
            summary.spaces.push(got);
        }
    }
}

/// How many links of `from` came before and were removed since.
fn removed_links(from: &ImportedSpace, earlier: &Brought) -> usize {
    let links = from.kept.iter().chain(&from.bookmarks).filter(|l| is_importable_url(&l.url));
    links.filter(|l| earlier.before(Kind::Link, &l.url) == Before::Removed).count()
}

/// What [`apply_import`] would do, without doing it.
pub fn plan_import(b: &Browser, space: SpaceId, bundle: &ImportBundle, origins: &Origins) -> ImportSummary {
    apply_import(&mut b.clone(), space, bundle, &mut origins.clone()).0
}

// ---- Tests -----------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session;

    /// [`apply_import`] with nothing brought before.
    fn apply(b: &mut Browser, space: SpaceId, bundle: &ImportBundle) -> (ImportSummary, Vec<HistoryEntry>) {
        apply_import(b, space, bundle, &mut Origins::default())
    }

    #[test]
    fn parses_chromium_bookmarks_recursively_and_skips_internal_urls() {
        let json = r#"{
            "roots": {
                "bookmark_bar": {
                    "name": "Bookmarks Bar",
                    "type": "folder",
                    "children": [
                        { "type": "url", "name": "Rust", "url": "https://www.rust-lang.org/" },
                        { "type": "url", "name": "Settings", "url": "chrome://settings" },
                        {
                            "type": "folder",
                            "name": "Reading",
                            "children": [
                                { "type": "url", "name": "HN", "url": "https://news.ycombinator.com/" }
                            ]
                        }
                    ]
                }
            }
        }"#;
        let bms = parse_chromium_bookmarks(json).unwrap();
        assert_eq!(bms.len(), 2);
        assert_eq!(bms[0].title, "Rust");
        assert_eq!(bms[0].folder.as_deref(), Some("Bookmarks Bar"));
        assert_eq!(bms[1].title, "HN");
        assert_eq!(bms[1].folder.as_deref(), Some("Reading"));
    }

    #[test]
    fn is_importable_url_rejects_control_whitespace_and_non_web_schemes() {
        assert!(is_importable_url("https://example.com/path?a=1"));
        assert!(is_importable_url("  HTTP://EXAMPLE.COM/  "));
        assert!(!is_importable_url("https://example.com/\nfoo"), "newline must be rejected");
        assert!(!is_importable_url("https://example.com/a\tb"), "tab must be rejected");
        assert!(!is_importable_url("https://example.com/a b"), "embedded space must be rejected");
        assert!(!is_importable_url("https://example.com/\u{0007}"), "control char must be rejected");
        assert!(!is_importable_url("javascript:alert(1)"));
        assert!(!is_importable_url("chrome://settings"));
        assert!(!is_importable_url("https://"));
    }

    #[test]
    fn parses_safari_bookmarks_json() {
        let json = r#"{
            "WebBookmarkType": "WebBookmarkTypeList",
            "Children": [
                {
                    "WebBookmarkType": "WebBookmarkTypeList",
                    "Title": "BookmarksBar",
                    "Children": [
                        {
                            "WebBookmarkType": "WebBookmarkTypeLeaf",
                            "URLString": "https://developer.apple.com/",
                            "URIDictionary": { "title": "Apple Developer" }
                        },
                        {
                            "WebBookmarkType": "WebBookmarkTypeLeaf",
                            "URLString": "javascript:void(0)",
                            "URIDictionary": { "title": "Bookmarklet" }
                        }
                    ]
                }
            ]
        }"#;
        let bms = parse_safari_bookmarks_json(json).unwrap();
        assert_eq!(bms.len(), 1);
        assert_eq!(bms[0].title, "Apple Developer");
        assert_eq!(bms[0].url, "https://developer.apple.com/");
    }

    #[test]
    fn merges_history_with_bookmarks() {
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let mut h = Vec::new();
        let bundle = ImportBundle {
            home: ImportedSpace {
                kept: vec![
                    ImportedBookmark { title: "Rust".into(), url: "https://www.rust-lang.org/".into(), folder: None },
                    ImportedBookmark { title: "Docs".into(), url: "https://docs.rs/".into(), folder: None },
                ],
                ..Default::default()
            },
            history: vec![ImportedHistory { url: "https://github.com/".into(), title: "GitHub".into(), visits: 12, last: 1_700_000_000 }],
            ..Default::default()
        };
        let (summary, pages) = apply(&mut b, sp, &bundle);
        session::merge(&mut h, pages);
        assert_eq!(summary.bookmarks_added, 2);
        assert_eq!(summary.pinned_added, 0, "never invents pins");
        assert_eq!(summary.history_added, 1);
        assert_eq!(b.current().kept.len(), 2);
        assert!(h.iter().any(|x| x.url == "https://github.com/" && x.visits == 12));
    }

    /// Importing goes by the same rule as browsing: only the oldest pages beyond the cap go, and
    /// a bookmark, which nobody visited here, never takes the place of a visit.
    #[test]
    fn an_import_over_a_full_history_keeps_every_visit_newer_than_what_it_brings() {
        let cap = session::HISTORY_CAP;
        let full: Vec<HistoryEntry> = (0..cap as u64)
            .map(|i| HistoryEntry { url: format!("https://visited.example/{i}"), title: String::new(), visits: 3, last: 1_797_000_000 + i })
            .collect();
        let bundle = ImportBundle {
            home: ImportedSpace {
                bookmarks: vec![
                    ImportedBookmark { title: "New".into(), url: "https://bookmark.example/".into(), folder: None },
                    ImportedBookmark { title: "Known".into(), url: "https://visited.example/7".into(), folder: None },
                ],
                ..Default::default()
            },
            history: vec![
                ImportedHistory { url: "https://newer.example/".into(), title: "Newer".into(), visits: 2, last: 1_798_000_000 },
                ImportedHistory { url: "https://older.example/".into(), title: "Older".into(), visits: 9, last: 1_600_000_000 },
                ImportedHistory { url: "https://visited.example/9".into(), title: "Seen elsewhere".into(), visits: 1, last: 1_600_000_000 },
            ],
            ..Default::default()
        };
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let mut h = full.clone();
        session::merge(&mut h, apply(&mut b, sp, &bundle).1);
        assert_eq!(h.len(), cap, "an import never cuts history below what browsing keeps");
        let has = |u: &str| h.iter().any(|x| x.url == u);
        assert!(has("https://newer.example/") && !has("https://visited.example/0"), "one newer visit takes the oldest one's place");
        assert!(has("https://visited.example/1"), "and only that one's");
        assert!(!has("https://older.example/") && !has("https://bookmark.example/"));
        for u in ["https://visited.example/7", "https://visited.example/9"] {
            let was = full.iter().find(|x| x.url == u).unwrap();
            let now = h.iter().find(|x| x.url == u).unwrap();
            assert_eq!((now.last, now.visits), (was.last, was.visits), "{u}: an import does not make a visit newer, older or more frequent");
        }
    }

    #[test]
    fn parses_search_bookmarks_recursively_and_skips_non_web_urls() {
        let json = r#"[
            { "id": "1", "title": "Root Link", "url": "https://root.example/" },
            { "id": "2", "title": "Bad", "url": "javascript:alert(1)" },
            {
                "id": "3",
                "title": "Work",
                "children": [
                    { "id": "4", "title": "Docs", "url": "https://docs.example/" },
                    {
                        "id": "5",
                        "title": "Deep",
                        "children": [
                            {
                                "id": "6",
                                "title": "Nested",
                                "children": [
                                    { "id": "7", "title": "Leaf", "url": "https://leaf.example/a" }
                                ]
                            }
                        ]
                    }
                ]
            }
        ]"#;
        let bms = parse_search_bookmarks(json).unwrap();
        assert_eq!(bms.len(), 3);
        assert_eq!((bms[0].title.as_str(), bms[0].folder.as_deref()), ("Root Link", None));
        assert_eq!((bms[1].title.as_str(), bms[1].folder.as_deref()), ("Docs", Some("Work")));
        assert_eq!((bms[2].title.as_str(), bms[2].folder.as_deref()), ("Leaf", Some("Nested")));
        assert!(parse_search_bookmarks(r#"{"not":"an array"}"#).is_err());

        // Duplicate nested folder names are disambiguated with their parent folder.
        let dup_json = r#"[
            { "id": "w", "title": "Work", "children": [
                { "id": "wd", "title": "Docs", "children": [{ "id": "1", "title": "A", "url": "https://a.example/" }] }
            ]},
            { "id": "p", "title": "Personal", "children": [
                { "id": "pd", "title": "Docs", "children": [{ "id": "2", "title": "B", "url": "https://b.example/" }] }
            ]}
        ]"#;
        let dups = parse_search_bookmarks(dup_json).unwrap();
        assert_eq!(dups[0].folder.as_deref(), Some("Work / Docs"));
        assert_eq!(dups[1].folder.as_deref(), Some("Personal / Docs"));

        // 3-level collisions climb ancestors until distinct, and long parents preserve the leaf name.
        let deep_dup = r#"[
            { "id": "c", "title": "Clients", "children": [
                { "id": "a1", "title": "Acme", "children": [
                    { "id": "d1", "title": "Docs", "children": [{ "id": "1", "title": "C", "url": "https://c.example/" }] }
                ]}
            ]},
            { "id": "ar", "title": "Archive", "children": [
                { "id": "a2", "title": "Acme", "children": [
                    { "id": "d2", "title": "Docs", "children": [{ "id": "2", "title": "A", "url": "https://ar.example/" }] }
                ]}
            ]},
            { "id": "l1", "title": "International partnerships team alpha", "children": [
                { "id": "k1", "title": "Contracts", "children": [{ "id": "3", "title": "K1", "url": "https://k1.example/" }] }
            ]},
            { "id": "l2", "title": "International partnerships office beta", "children": [
                { "id": "k2", "title": "Contracts", "children": [{ "id": "4", "title": "K2", "url": "https://k2.example/" }] }
            ]}
        ]"#;
        let deep_bms = parse_search_bookmarks(deep_dup).unwrap();
        assert_ne!(deep_bms[0].folder, deep_bms[1].folder, "3-level colliding folders must stay distinct");
        assert!(deep_bms[0].folder.as_deref().unwrap().ends_with("Docs"));
        assert!(deep_bms[1].folder.as_deref().unwrap().ends_with("Docs"));
        assert!(deep_bms[2].folder.as_deref().unwrap().ends_with("Contracts"), "leaf folder name must be preserved");
        assert!(deep_bms[3].folder.as_deref().unwrap().ends_with("Contracts"), "leaf folder name must be preserved");
        assert_ne!(deep_bms[2].folder, deep_bms[3].folder, "long colliding parent names must still produce distinct folder names");
    }

    #[test]
    fn parses_search_session_tabs_archive_and_icloud_spaces_and_applies_them() {
        let session_json = r#"{
            "tabs": [
                { "url": "https://pin.example/", "title": "Pin", "pinID": "p1", "pin": "P" },
                { "url": "https://open1.example/", "title": "Open 1", "pinID": "" },
                { "url": "https://open1.example/", "title": "Open 1 Dup" },
                { "url": "chrome://settings", "title": "Internal" },
                { "url": "https://open2.example/", "title": "Open 2" }
            ],
            "active": 1
        }"#;
        let tabs = parse_search_session_tabs(session_json).unwrap();
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].url, "https://open1.example/");
        assert_eq!(tabs[1].url, "https://open2.example/");

        let archive_json = r#"[
            { "id": "1", "url": "https://closed1.example/", "title": "Closed 1", "closed": "2026-12-26T22:29:25Z" },
            { "id": "2", "url": "javascript:void(0)", "title": "Bad", "closed": "2026-12-26T22:29:25Z" }
        ]"#;
        let archive = parse_search_archive(archive_json).unwrap();
        assert_eq!(archive.len(), 1);
        assert_eq!(archive[0].url, "https://closed1.example/");

        // Base64 of `[{"id":"s1","name":"Personal","colour":0},{"id":"s2","name":"Work","colour":2}]`
        let icloud_json = r#"{"values":{"spaces":"W3siaWQiOiJzMSIsIm5hbWUiOiJQZXJzb25hbCIsImNvbG91ciI6MH0seyJpZCI6InMyIiwibmFtZSI6IldvcmsiLCJjb2xvdXIiOjJ9XQ=="}}"#;
        let spaces = parse_search_spaces(icloud_json).unwrap();
        assert_eq!(spaces.len(), 2);
        assert_eq!(spaces[1], ("s2".into(), "Work".into(), Some(2)));

        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let active_before = b.current().active;
        let bundle = ImportBundle {
            home: ImportedSpace {
                pins: vec![ImportedBookmark { title: "Pin".into(), url: "https://pin.example/".into(), folder: Some("Pinned".into()) }],
                tabs,
                ..Default::default()
            },
            archive,
            archive_name: "Search Browser Archive",
            spaces: vec![ImportedSpace {
                source: "search/s2".into(),
                name: "Work".into(),
                pins: vec![ImportedBookmark { title: "Work Pin".into(), url: "https://work.example/".into(), folder: Some("Pinned".into()) }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut origins = Origins::default();
        let (sum, _) = apply_import(&mut b, sp, &bundle, &mut origins);
        assert_eq!((sum.pinned_added, sum.tabs_added, sum.archived_added, sum.spaces_added), (2, 2, 1, 1));
        assert_eq!(b.active_space, sp, "active space stays on target space");
        assert_eq!(b.current().active, active_before, "active tab stays unchanged");
        assert!(b.current().folders.iter().any(|f| f.name == "Search Browser Archive"), "archive.json lands in a permanent kept folder");
        assert!(b.archived_folders.is_empty(), "archived tabs are not put on the auto-expiring 30-day Shelf");
        let work_sp = b.spaces.iter().find(|s| s.name == "Work").expect("Work space created");
        assert_eq!(work_sp.pinned.len(), 1);
        assert_eq!(work_sp.active, None, "extra Space active tab stays unset rather than jumping to last pin");

        // Retrying the exact same import must be idempotent (zero duplicate pins, bookmarks, tabs, archived links, or Spaces).
        let (sum_retry, _) = apply_import(&mut b, sp, &bundle, &mut origins);
        assert_eq!(
            (sum_retry.pinned_added, sum_retry.bookmarks_added, sum_retry.tabs_added, sum_retry.archived_added, sum_retry.spaces_added),
            (0, 0, 0, 0, 0)
        );
        assert_eq!(b.current().folders.iter().filter(|f| f.name == "Search Browser Archive").count(), 1);
    }

    #[test]
    fn parses_search_pins_across_spaces_and_deduplicates() {
        let json = r#"{
            "space-b": [
                { "id": "p2", "home": "https://dup.example/", "title": "Dup B", "letter": "D", "titled": true },
                { "id": "p3", "home": "https://b.example/", "title": "Beta", "letter": "B", "titled": true }
            ],
            "space-a": [
                { "id": "p1", "home": "https://dup.example/", "title": "Dup A", "letter": "D", "titled": true },
                { "id": "p4", "home": "about:blank", "title": "Blank" }
            ]
        }"#;
        let pins = parse_search_pins(json).unwrap();
        assert_eq!(pins.len(), 2);
        assert_eq!((pins[0].title.as_str(), pins[0].url.as_str(), pins[0].folder.as_deref()), ("Dup A", "https://dup.example/", Some("Pinned")));
        assert_eq!((pins[1].title.as_str(), pins[1].url.as_str(), pins[1].folder.as_deref()), ("Beta", "https://b.example/", Some("Pinned")));
        assert!(parse_search_pins("[]").is_err());
    }

    #[test]
    fn parses_search_history_converts_apple_epoch_sorts_and_caps() {
        let json = r#"[
            { "key": "a", "url": "https://older.example/", "title": "Older", "count": 2, "last": 800000000.9 },
            { "key": "b", "url": "https://newest.example/", "title": "Newest", "count": 0, "last": 820338481.5 },
            { "key": "c", "url": "chrome://settings", "title": "Internal", "count": 9, "last": 900000000.0 },
            { "key": "d", "url": "https://mid.example/", "title": "Mid", "count": 7, "last": 810000000.0 }
        ]"#;
        let h = parse_search_history(json, 2).unwrap();
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].url, "https://newest.example/");
        assert_eq!(h[0].visits, 1, "zero count clamps to 1");
        assert_eq!(h[0].last, 820_338_481 + 978_307_200, "Apple CFAbsoluteTime + 978307200 = Unix seconds");
        assert_eq!(h[1].url, "https://mid.example/");
        assert_eq!(h[1].visits, 7);
        assert!(parse_search_history("{}", 300).is_err());
    }

    #[test]
    fn apply_import_pins_all_explicit_pins_creates_kept_folders_and_preserves_active_tab() {
        // 1 explicit pin + 5 bookmarks -> only the 1 explicit pin is pinned, all 5 bookmarks land in kept folders,
        // and the active tab stays as it was before import.
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let active_before = b.current().active;
        let bundle_one = ImportBundle {
            home: ImportedSpace {
                pins: vec![ImportedBookmark { title: "Only Pin".into(), url: "https://pin.example/1".into(), folder: Some("Pinned".into()) }],
                bookmarks: (1..=5)
                    .map(|i| ImportedBookmark { title: format!("BM {i}"), url: format!("https://bm.example/{i}"), folder: Some("Reading".into()) })
                    .collect(),
                ..Default::default()
            },
            ..Default::default()
        };
        let (sum1, _) = apply(&mut b, sp, &bundle_one);
        assert_eq!(sum1.pinned_added, 1);
        assert_eq!(sum1.bookmarks_added, 5);
        assert_eq!(b.current().pinned.len(), 1);
        assert_eq!(b.current().folders.len(), 1, "bookmarks become kept folders in the sidebar");
        assert_eq!(b.current().folders[0].name, "Reading");
        assert_eq!(b.current().active, active_before, "active tab is preserved after import");

        // 9 explicit pins -> all 9 are pinned.
        let mut b9 = Browser::new("Personal");
        let sp9 = b9.active_space;
        let bundle_nine = ImportBundle {
            home: ImportedSpace {
                pins: (1..=9)
                    .map(|i| ImportedBookmark { title: format!("Pin {i}"), url: format!("https://pin.example/{i}"), folder: Some("Pinned".into()) })
                    .collect(),
                ..Default::default()
            },
            ..Default::default()
        };
        let (sum9, _) = apply(&mut b9, sp9, &bundle_nine);
        assert_eq!(sum9.pinned_added, 9);
        assert_eq!(sum9.bookmarks_added, 0);
        assert_eq!(b9.current().pinned.len(), 9);

        // No pins + loose bookmarks + duplicate URLs across folders:
        // zero invented pins, loose bookmarks land in "Bookmarks" folder, and bookmarks_added counts only
        // actually added unique links.
        let mut b0 = Browser::new("Personal");
        let sp0 = b0.active_space;
        let bundle_nopins = ImportBundle {
            home: ImportedSpace { bookmarks: vec![
                ImportedBookmark { title: "Loose 1".into(), url: "https://loose.example/1".into(), folder: None },
                ImportedBookmark { title: "Loose 2".into(), url: "https://loose.example/2".into(), folder: None },
                ImportedBookmark { title: "Dup A".into(), url: "https://dup.example/".into(), folder: Some("A".into()) },
                ImportedBookmark { title: "Dup B".into(), url: "https://dup.example/".into(), folder: Some("B".into()) },
            ], ..Default::default() },
            ..Default::default()
        };
        let (sum0, _) = apply(&mut b0, sp0, &bundle_nopins);
        assert_eq!(sum0.pinned_added, 0, "never invent pins");
        assert_eq!(sum0.bookmarks_added, 4, "a page in two folders is in both");
        assert!(b0.current().pinned.is_empty());
        assert!(b0.current().folders.iter().any(|f| f.name == "Bookmarks"), "loose bookmarks land in Bookmarks folder");
    }

    fn link(url: &str) -> ImportedBookmark {
        ImportedBookmark { title: url.into(), url: format!("https://{url}.example/"), folder: None }
    }
    fn open(url: &str) -> ImportedTab {
        ImportedTab { title: url.into(), url: format!("https://{url}.example/") }
    }
    fn titles<'a>(b: &Browser, ids: impl IntoIterator<Item = &'a TabId>) -> Vec<String> {
        ids.into_iter().map(|&id| b.tab(id).unwrap().title.clone()).collect()
    }

    /// Every kind of thing lands under the feature that does the same, nothing is opened or
    /// selected, and doing it twice adds nothing.
    #[test]
    fn each_part_of_a_space_lands_under_the_feature_that_does_the_same() {
        let own = |hex: &str| Some(SpaceColor::Own(hex.into()));
        let bundle = ImportBundle {
            spaces: vec![
                ImportedSpace {
                    source: "arc/1".into(),
                    name: "Studio".into(),
                    colour: own("#ff8000"),
                    pins: vec![link("mail")],
                    kept: vec![link("board"), link("chat")],
                    bookmarks: vec![ImportedBookmark { folder: Some("Specs".into()), ..link("rfc") }],
                    groups: vec![
                        ImportedGroup { name: "Trip".into(), colour: Some(SpaceColor::Palette(2)), tabs: vec![open("train"), open("hotel")] },
                        ImportedGroup { name: "Trip".into(), colour: None, tabs: vec![open("boat")] },
                    ],
                    tabs: vec![open("one"), open("two")],
                    splits: vec![ImportedSplit { a: open("one").url, b: open("two").url, stacked: true }],
                    ..Default::default()
                },
                ImportedSpace { source: "arc/2".into(), name: "Home".into(), tabs: vec![open("one")], ..Default::default() },
                ImportedSpace { source: "arc/3".into(), name: "Home".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let mut b = Browser::new_profile();
        let first = b.active_space;
        let mut origins = Origins::default();
        let (sum, pages) = apply_import(&mut b, first, &bundle, &mut origins);
        let names = |b: &Browser| b.spaces.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&b), ["Studio", "Work", "Home", "Home 2"], "the unused first Space is taken over, not left empty");
        assert_eq!((sum.spaces_added, sum.pinned_added, sum.bookmarks_added, sum.tabs_added, sum.folders_added), (3, 1, 3, 6, 3));
        let got: Vec<_> = sum.spaces.iter().map(|a| (a.name.as_str(), a.fresh, a.pins, a.links, a.folders, a.tabs)).collect();
        assert_eq!(got, [("Studio", true, 1, 3, 3, 5), ("Home", true, 0, 0, 0, 1), ("Home 2", true, 0, 0, 0, 0)]);
        let sp = b.space(first).unwrap();
        assert_eq!(sp.color.as_deref(), Some("#ff8000"));
        assert_eq!((titles(&b, &sp.pinned), titles(&b, &sp.kept), titles(&b, &sp.tabs)), (vec!["mail".to_string()], vec!["board".into(), "chat".into()], vec!["one".into(), "two".into()]));
        let folders: Vec<_> = sp.folders.iter().map(|f| (f.name.as_str(), f.section, f.color.clone(), f.open, titles(&b, &f.tabs))).collect();
        assert_eq!(
            folders,
            [
                ("Specs", Section::Kept, None, false, vec!["rfc".to_string()]),
                ("Trip", Section::Regular, Some(SpaceColor::Palette(2)), false, vec!["train".into(), "hotel".into()]),
                ("Trip (2)", Section::Regular, None, false, vec!["boat".into()]),
            ]
        );
        assert_eq!(sp.splits.len(), 1);
        assert_eq!((sp.splits[0].a, sp.splits[0].b, sp.splits[0].axis), (sp.tabs[0], sp.tabs[1], crate::model::Axis::Column));
        assert_eq!((b.active_space, b.active_tab()), (first, None));
        assert!(b.tabs.values().all(|t| !t.loading));
        assert_eq!(pages.len(), 10);
        assert_eq!(b.check(), Vec::<String>::new());

        let once = b.clone();
        assert_eq!(apply_import(&mut b, first, &bundle, &mut origins).0, ImportSummary { already: 3, ..Default::default() });
        assert!(b.same_but_for_page_news(&once), "a second time changes nothing");

        // The person goes on: the pin and a kept link move to other pages, a Space gets another
        // name, one is signed out of everything, and the import is into another Space on screen.
        for title in ["mail", "board"] {
            let id = *b.tabs.iter().find(|(_, t)| t.title == title).unwrap().0;
            b.tab_mut(id).unwrap().url = format!("https://{title}.example/u/0/#inbox");
        }
        b.rename_space(first, "Atelier").unwrap();
        let home = b.spaces.iter().find(|s| s.name == "Home").unwrap().id;
        let (old, new) = b.renew_jar(home).unwrap();
        assert!(origins.jar_renewed(old, new) && !origins.jar_renewed(old, new));
        let work = b.spaces[1].id;
        let gone_on = b.clone();
        let mut origins: Origins = serde_json::from_str(&serde_json::to_string(&origins).unwrap()).unwrap();
        assert_eq!(apply_import(&mut b, work, &bundle, &mut origins).0, ImportSummary { already: 3, ..Default::default() });
        assert!(b.same_but_for_page_news(&gone_on), "nor does one after that");
    }

    #[test]
    fn a_space_in_use_keeps_its_name_its_colour_and_its_tabs() {
        let mut b = Browser::new("Personal");
        let first = b.active_space;
        let mine = b.new_tab(first, "https://mine.example/").unwrap();
        let work = b.new_space_background("Work");
        b.add_kept_link(work, "https://mine.example/", "Mine", None, None).unwrap();
        b.set_color(work, SpaceColor::Own("#123456".into())).unwrap();
        let bundle = ImportBundle {
            spaces: vec![
                ImportedSpace { name: "Studio".into(), tabs: vec![open("a")], ..Default::default() },
                ImportedSpace { name: "work".into(), colour: Some(SpaceColor::Palette(3)), kept: vec![link("k")], ..Default::default() },
            ],
            ..Default::default()
        };
        apply(&mut b, first, &bundle);
        assert_eq!(b.spaces.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Personal", "Work", "Studio", "work 2"], "nothing goes into a Space in use because of its name");
        assert_eq!((b.current().tabs.clone(), b.current().active), (vec![mine], Some(mine)));
        assert_eq!((b.space(work).unwrap().color.as_deref(), b.space(work).unwrap().kept.len()), (Some("#123456"), 1));
    }

    #[test]
    fn a_profile_named_like_the_space_imported_into_stays_apart_and_chosen_colours_stay() {
        let own = Some(SpaceColor::Own("#ff8000".into()));
        let bundle = ImportBundle {
            home: ImportedSpace { tabs: vec![open("work")], ..Default::default() },
            spaces: vec![
                ImportedSpace { source: "chrome/P1".into(), name: "Personal".into(), tabs: vec![open("mine")], ..Default::default() },
                ImportedSpace { source: "chrome/P2".into(), name: "Work".into(), colour: own.clone(), ..Default::default() },
            ],
            ..Default::default()
        };
        let mut b = Browser::new_profile();
        let (first, work) = (b.active_space, b.spaces[1].id);
        let mut picked = b.clone();
        let mut origins = Origins::default();
        apply_import(&mut b, first, &bundle, &mut origins);
        let once = b.clone();
        apply_import(&mut b, first, &bundle, &mut origins);
        assert!(b.same_but_for_page_news(&once));
        assert_eq!(b.spaces.iter().map(|s| (s.name.as_str(), titles(&b, &s.tabs))).collect::<Vec<_>>(), [("Personal", vec!["work".to_string()]), ("Work", vec![]), ("Personal 2", vec!["mine".into()])]);
        assert_eq!(b.space(work).unwrap().color.as_deref(), Some("#ff8000"), "an unused Space takes the colour");

        picked.set_color(work, SpaceColor::Palette(4)).unwrap();
        apply(&mut picked, first, &bundle);
        assert_eq!((picked.space(work).unwrap().color.clone(), picked.space(work).unwrap().hue), (None, 4), "but not over one that was picked");
    }

    #[test]
    fn a_short_bookmarks_bar_stays_in_sight_and_a_long_one_goes_in_a_folder() {
        let file = |n: usize| {
            let loose: Vec<Value> = (0..n).map(|i| serde_json::json!({ "type": "url", "name": format!("L{i}"), "url": format!("https://l{i}.example/") })).collect();
            let mut bar = loose;
            bar.push(serde_json::json!({ "type": "folder", "name": "Dev", "children": [{ "type": "url", "name": "D", "url": "https://d.example/" }] }));
            serde_json::json!({ "roots": {
                "bookmark_bar": { "type": "folder", "name": "Bookmarks bar", "children": bar },
                "other": { "type": "folder", "name": "Other bookmarks", "children": [{ "type": "url", "name": "O", "url": "https://o.example/" }] },
            } })
            .to_string()
        };
        let folders = |b: &[ImportedBookmark]| b.iter().map(|b| b.folder.clone().unwrap()).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>();
        let (kept, rest) = keep_bookmarks(place_chromium_bookmarks(&file(LOOSE_BAR_LINKS)).unwrap());
        assert_eq!((kept.len(), folders(&rest)), (LOOSE_BAR_LINKS, vec!["Dev".to_string(), "Other bookmarks".into()]));
        let mine = file(1).replace("l0.example", "account.example").replace("d.example", "account-dev.example");
        let (kept, rest) = keep_bookmarks(place_chromium_files(&[mine.clone(), file(1)]).0);
        assert_eq!((kept.len(), folders(&rest)), (2, vec!["Dev".to_string(), "Dev (2)".into(), "Other bookmarks".into()]), "a signed-in Chrome has two files");
        let (placed, trouble) = place_chromium_files(&[mine[..40].to_string(), file(1)]);
        assert_eq!((placed.len(), trouble.is_some()), (3, true), "one that is broken does not cost the other");
        let (kept, rest) = keep_bookmarks(place_chromium_bookmarks(&file(LOOSE_BAR_LINKS + 1)).unwrap());
        assert_eq!((kept.len(), folders(&rest)), (0, vec!["Bookmarks bar".to_string(), "Dev".into(), "Other bookmarks".into()]));
    }

    #[test]
    fn safaris_own_lists_go_by_names_a_person_knows() {
        let leaf = |t: &str| serde_json::json!({ "WebBookmarkType": "WebBookmarkTypeLeaf", "URLString": format!("https://{t}.example/"), "URIDictionary": { "title": t } });
        let src = serde_json::json!({ "Children": [
            { "Title": "BookmarksBar", "Children": [leaf("fav"), { "Title": "News", "Children": [leaf("paper")] }] },
            { "Title": "BookmarksMenu", "Children": [leaf("menu")] },
            { "Title": "com.apple.ReadingList", "Children": [leaf("later")] },
        ] })
        .to_string();
        let (kept, rest) = keep_bookmarks(place_safari_bookmarks(&src).unwrap());
        assert_eq!(kept.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["fav"]);
        let rest: Vec<_> = rest.iter().map(|b| (b.title.as_str(), b.folder.as_deref().unwrap())).collect();
        assert_eq!(rest, [("paper", "News"), ("menu", "Bookmarks Menu"), ("later", "Reading List")]);
    }

    #[test]
    fn firefoxs_folders_keep_their_names_and_tags_bring_nothing_twice() {
        let row = |id, parent, title: &str| FirefoxBookmark { id, parent, folder: true, title: title.into(), url: String::new() };
        let page = |id, parent, title: &str| FirefoxBookmark { id, parent, folder: false, title: title.into(), url: format!("https://{title}.example/") };
        let rows = [
            row(1, 0, ""), row(2, 1, "menu"), row(3, 1, "toolbar"), row(4, 1, "tags"), row(5, 1, "unfiled"), row(6, 2, "Huts"), row(7, 6, "Alps"), row(8, 4, "a tag"), row(9, 9, "itself"), row(10, 11, ""), row(11, 10, ""),
            page(20, 3, "bar"), page(21, 7, "hut"), page(22, 8, "hut"), page(23, 5, "loose"), page(24, 9, "broken"), page(25, 77, "orphan"), page(26, 10, "ring"),
        ];
        let (kept, rest) = keep_bookmarks(place_firefox_bookmarks(&rows));
        assert_eq!(kept.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["bar"]);
        let rest: Vec<_> = rest.iter().map(|b| (b.title.as_str(), b.folder.as_deref())).collect();
        assert_eq!(rest, [("hut", Some("Alps")), ("loose", Some("Other Bookmarks")), ("broken", Some("itself")), ("orphan", None), ("ring", None)]);
    }

    /// Two folders of one name, two that differ only past a folder's length, and one of the
    /// name of its list: each stays a folder of its own, in every format, and is found again.
    #[test]
    fn two_folders_never_become_one_and_a_page_in_two_is_in_both() {
        let page = |t: &str| serde_json::json!({ "type": "url", "name": t, "url": format!("https://{t}.example/") });
        let folder = |n: &str, c: Vec<Value>| serde_json::json!({ "type": "folder", "name": n, "children": c });
        let src = serde_json::json!({ "roots": {
            "bookmark_bar": folder("Bar", vec![
                page("mail"), folder("Clients", vec![page("a")]), folder("clients", vec![page("b")]), folder("Read later", vec![page("mail")]),
                folder("Quarterly planning and roadmap 2025 archive", vec![page("c")]), folder("Quarterly planning and roadmap 2026 archive", vec![page("d")]),
            ]),
            "other": folder("Other", vec![page("e"), folder("Clients", vec![page("f")]), folder("Other", vec![page("g")])]),
        } });
        let placed = place_chromium_bookmarks(&src.to_string()).unwrap();
        let (kept, bookmarks) = keep_bookmarks(placed);
        let bundle = ImportBundle { home: ImportedSpace { kept, bookmarks, ..Default::default() }, ..Default::default() };
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let (sum, _) = apply(&mut b, sp, &bundle);
        let folders: Vec<_> = b.current().folders.iter().map(|f| (f.name.as_str(), titles(&b, &f.tabs).join(" "))).collect();
        let want = [
            ("Clients", "a"), ("clients (2)", "b"), ("Read later", "mail"), ("Quarterly planning and roadmap 2", "c"), ("Quarterly planning and roadm (2)", "d"),
            ("Other", "e"), ("Clients (3)", "f"), ("Other (2)", "g"),
        ];
        assert_eq!(folders, want.map(|(n, t)| (n, t.to_string())));
        assert_eq!((titles(&b, &b.current().kept), sum.bookmarks_added, sum.folders_added, sum.already), (vec!["mail".to_string()], 9, 8, 0));
        let once = b.clone();
        assert_eq!(apply(&mut b, sp, &bundle).0, ImportSummary { already: 9, ..Default::default() });
        assert!(b.same_but_for_page_news(&once));

        let leaf = |t: &str| serde_json::json!({ "WebBookmarkType": "WebBookmarkTypeLeaf", "URLString": format!("https://{t}.example/"), "URIDictionary": { "title": t } });
        let safari = serde_json::json!({ "Children": [{ "Title": "BookmarksBar", "Children": [{ "Title": "News", "Children": [leaf("x")] }] }, { "Title": "News", "Children": [leaf("y")] }] });
        let names = |b: Vec<ImportedBookmark>| b.into_iter().map(|b| b.folder.unwrap()).collect::<Vec<_>>();
        assert_eq!(names(parse_safari_bookmarks_json(&safari.to_string()).unwrap()), ["News", "News (2)"]);
        assert_eq!(read_search_bookmarks(r#"[{"url":"javascript:0"},{"title":"F","children":[{"url":"https://x.example/"},{"url":"file:///x"}]}]"#).map(|r| (r.0.len(), r.1)), Ok((1, 2)));
        let search = r#"[{"title":"News","children":[{"url":"https://x.example/"}]},{"title":"News","children":[{"url":"https://y.example/"}]}]"#;
        assert_eq!(names(parse_search_bookmarks(search).unwrap()), ["News", "News (2)"]);
        let html = r#"<DL><DT><H3>News</H3><DL><DT><A HREF="https://x.example/">x</A></DL><DT><H3>News</H3><DL><DT><A HREF="https://y.example/">y</A></DL></DL>"#;
        assert_eq!(names(crate::bookmark_import::parse_netscape_html_bookmarks(html).unwrap()), ["News", "News (2)"]);
        let row = |id, parent, title: &str| FirefoxBookmark { id, parent, folder: true, title: title.into(), url: String::new() };
        let mark = |id, parent, url: &str| FirefoxBookmark { id, parent, folder: false, title: String::new(), url: url.into() };
        let rows = [row(1, 0, ""), row(2, 1, "menu"), row(3, 1, "toolbar"), row(4, 2, "News"), row(5, 3, "News"), mark(6, 4, "https://x.example/"), mark(7, 5, "https://y.example/"), mark(8, 5, "javascript:0"), mark(9, 5, "place:sort=8")];
        let placed = place_firefox_bookmarks(&rows);
        assert_eq!(not_web(&placed), 1, "a bookmarklet is counted, Firefox's own search is not");
        assert_eq!(names(by_folder(placed)), ["News", "News (2)"]);
        assert_eq!(names(apart(&[ImportedBookmark { folder: Some("News".into()), ..link("a") }], vec![ImportedBookmark { folder: Some("News".into()), ..link("b") }, link("c")])), ["News (2)", "Bookmarks"]);
    }

    /// The archive goes into the folder there is, in whichever Space, and a home Space is remembered.
    #[test]
    fn an_archive_is_kept_once_wherever_it_went() {
        let bundle = ImportBundle {
            spaces: vec![ImportedSpace { source: "arc/1".into(), name: "Studio".into(), kept: vec![link("old")], ..Default::default() }],
            archive: vec![open("old"), open("older")],
            archive_name: "Arc Archive",
            ..Default::default()
        };
        let mut b = Browser::new_profile();
        let (first, work) = (b.active_space, b.spaces[1].id);
        let mut origins = Origins::default();
        assert_eq!(apply_import(&mut b, work, &bundle, &mut origins).0.archived_added, 2, "a page kept elsewhere too");
        let studio = b.spaces.iter().find(|s| s.name == "Studio").unwrap();
        assert_eq!(studio.folders.len(), 1, "with the Spaces it came from");
        assert_eq!(apply_import(&mut b, first, &bundle, &mut origins).0.archived_added, 0);
        assert_eq!(b.spaces.iter().flat_map(|s| &s.folders).count(), 1);

        // From a browser with a home of its own (Search Browser), into one Space and then another.
        let bundle = ImportBundle { home: ImportedSpace { source: "search/Search".into(), pins: vec![link("pin")], ..Default::default() }, archive: vec![open("old")], archive_name: "Search Browser Archive", ..Default::default() };
        assert_eq!(apply_import(&mut b, first, &bundle, &mut origins).0.archived_added, 1);
        assert_eq!(origins.space(&b, "search/Search"), Some(first));
        assert_eq!(apply_import(&mut b, work, &bundle, &mut origins).0.archived_added, 0);
        // One more since joins the folder, though the import is into another Space.
        let more = ImportBundle { archive: vec![open("old"), open("since")], ..bundle };
        assert_eq!(apply_import(&mut b, work, &more, &mut origins).0.archive_space, Some(first));
        assert_eq!(b.spaces.iter().flat_map(|s| &s.folders).filter(|f| f.name == "Search Browser Archive").count(), 1);
    }

    /// The same when the browser got a Space of its own: under another name, or thrown away.
    #[test]
    fn an_archive_beside_a_crowd_of_folders_comes_once_too() {
        let bundle = ImportBundle {
            home: ImportedSpace { source: "search/Search".into(), bookmarks: (0..=FOLDERS_IN_SIGHT).map(|i| ImportedBookmark { folder: Some(format!("F{i}")), ..link(&format!("l{i}")) }).collect(), ..Default::default() },
            archive: vec![open("old1"), open("old2")],
            archive_name: "Search Browser Archive",
            ..Default::default()
        }
        .home_apart("Search Browser");
        let (mut b, mut origins) = (Browser::new_profile(), Origins::default());
        let first = b.active_space;
        assert_eq!(apply_import(&mut b, first, &bundle, &mut origins).0.archived_added, 2);
        let sp = b.spaces.iter().find(|s| s.name == "Search Browser").unwrap();
        let (sp, archive) = (sp.id, sp.folders.iter().find(|f| f.name == "Search Browser Archive").unwrap().id);
        b.rename_folder(sp, archive, "Later").unwrap();
        let (sum, _) = apply_import(&mut b, first, &bundle, &mut origins);
        assert_eq!((sum.archived_added, sum.removed), (0, 0));
        b.remove_folder_and_tabs(sp, archive).unwrap();
        let (sum, _) = apply_import(&mut b, first, &bundle, &mut origins);
        assert_eq!((sum.archived_added, sum.removed), (0, 2));
    }

    /// The person's own pin is no reason for a second one, wherever its tab has gone.
    #[test]
    fn a_site_the_person_pinned_is_not_pinned_twice() {
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        let own = b.new_tab(sp, "https://mail.example/").unwrap();
        b.pin(own).unwrap();
        b.tab_mut(own).unwrap().url = "https://mail.example/u/0/#inbox".into();
        let bundle = ImportBundle { home: ImportedSpace { pins: vec![link("mail")], ..Default::default() }, ..Default::default() };
        assert_eq!((apply(&mut b, sp, &bundle).0.pinned_added, b.current().pinned.len()), (0, 1));
    }

    /// Thousands of bookmarks take time by their number, not by its square: that would keep this test
    /// going for minutes.
    #[test]
    fn a_large_collection_is_merged_without_a_look_at_every_link_for_each() {
        let bookmarks: Vec<ImportedBookmark> = (0..40_000)
            .map(|i| ImportedBookmark { title: format!("T{i}"), url: format!("https://site{i}.example/"), folder: Some(format!("F{}", i % 200)) })
            .collect();
        let bundle = ImportBundle { home: ImportedSpace { bookmarks, ..Default::default() }, ..Default::default() };
        let mut b = Browser::new("Personal");
        let sp = b.active_space;
        assert_eq!(apply(&mut b, sp, &bundle).0.bookmarks_added, 40_000);
        assert_eq!(apply(&mut b, sp, &bundle).0.already, 40_000);
        assert_eq!(ImportSummary { history_added: 4210, ..Default::default() }.parts()[0].1, "4,210 pages of history");
    }

    /// Many folders would push New tab out of sight: they get a Space of their own, found again, and
    /// the Space the person starts in is left alone. The plan says what then happens, and does none of it.
    #[test]
    fn a_crowd_of_folders_can_have_a_space_of_its_own_and_the_plan_tells_the_truth() {
        let with = |n: usize| ImportBundle {
            home: ImportedSpace {
                source: "chrome/Default".into(),
                pins: vec![link("pin")],
                bookmarks: (0..n).map(|i| ImportedBookmark { folder: Some(format!("F{i}")), ..link(&format!("l{i}")) }).collect(),
                ..Default::default()
            },
            spaces: vec![ImportedSpace { source: "chrome/P1".into(), name: "Work".into(), kept: vec![link("w")], ..Default::default() }],
            ..Default::default()
        };
        let bundle = with(FOLDERS_IN_SIGHT + 1).home_apart("Chrome");
        let mut b = Browser::new_profile();
        let first = b.active_space;
        let mut origins = Origins::default();
        let untouched = b.clone();
        let plan = plan_import(&b, first, &bundle, &origins);
        assert_eq!((&b, &origins), (&untouched, &Origins::default()));
        let (sum, _) = apply_import(&mut b, first, &bundle, &mut origins);
        assert_eq!(sum, plan);
        assert_eq!(b.spaces.iter().map(|s| (s.name.as_str(), s.folders.len())).collect::<Vec<_>>(), [("Personal", 0), ("Work", 0), ("Chrome", 9)]);
        assert_eq!(sum.spaces_added, 2, "the unused Work counts as one that came");
        // Whichever way it is asked for next, it goes where it went.
        let chrome = origins.space(&b, "chrome/Default").unwrap();
        assert_eq!(apply_import(&mut b, first, &bundle, &mut origins).0.spaces, []);
        assert_eq!(apply_import(&mut b, chrome, &with(9), &mut origins).0.spaces, []);
    }

    /// A Space that was let go of is made again, and never looked for by its name: one of the same name
    /// may be the person's own.
    #[test]
    fn a_space_let_go_of_is_not_taken_for_one_of_the_same_name() {
        let bundle = ImportBundle {
            left_out: 1,
            home: ImportedSpace { left_out: 2, ..Default::default() },
            spaces: vec![ImportedSpace { source: "chrome/P1".into(), name: "Client".into(), kept: vec![link("theirs")], left_out: 3, ..Default::default() }],
            ..Default::default()
        };
        let mut b = Browser::new_profile();
        let (first, mut origins) = (b.active_space, Origins::default());
        b.new_tab(first, "https://mine.example/").unwrap();
        assert_eq!(apply_import(&mut b, first, &bundle, &mut origins).0.left_out, 6);
        let client = b.spaces.iter().find(|s| s.name == "Client").unwrap().id;
        b.close_space(client).unwrap();
        let own = b.new_space_background("Client");
        b.add_kept_link(own, "https://own.example/", "Own", None, None).unwrap();
        apply_import(&mut b, first, &bundle, &mut origins);
        assert_eq!(titles(&b, &b.space(own).unwrap().kept), ["Own"]);
        assert!(b.spaces.iter().any(|s| s.name == "Client 2"));
    }

    // ---- Tests: a second import ------------------------------------------------------------------

    /// What came once does not come again: not after it was sorted into other Spaces, brought by hand,
    /// or removed, unless the person asks. When its Space is gone, it can start over.
    #[test]
    fn what_came_once_comes_again_only_when_asked() {
        let folder = |n: &str| ImportedBookmark { folder: Some(n.into()), ..link(n) };
        let bundle = ImportBundle {
            home: ImportedSpace { source: "chrome/Default".into(), pins: vec![link("pin")], bookmarks: vec![folder("home"), folder("trips"), folder("bills")], tabs: vec![open("tab")], ..Default::default() },
            archive: vec![open("away")],
            archive_name: "Archive",
            ..Default::default()
        };
        let again = ImportBundle { again: true, ..bundle.clone() };
        let (mut b, mut origins) = (Browser::new_profile(), Origins::default());
        let (first, work) = (b.active_space, b.spaces[1].id);
        // One folder by hand into Work, then everything: the rest comes, and that one stays there.
        crate::bookmark_import::apply_bookmark_import(&mut b, work, "Chrome", &crate::bookmark_import::group_bookmarks(vec![folder("trips")])).unwrap();
        origins.brought_by_hand("chrome/Default", ["https://trips.example/"]);
        assert_eq!(origins.space(&b, "chrome/Default"), None, "which says nothing of where the rest goes");
        let (sum, _) = apply_import(&mut b, first, &bundle, &mut origins);
        assert_eq!((sum.pinned_added, sum.bookmarks_added, sum.tabs_added, sum.archived_added, sum.already, sum.removed), (1, 2, 1, 1, 1, 0));

        // Sorted into Work, wholly.
        for f in b.space(first).unwrap().folders.iter().map(|f| f.id).collect::<Vec<_>>() {
            b.move_folder_to_space(f, work).unwrap();
        }
        let sorted = b.clone();
        let (sum, _) = apply_import(&mut b, first, &bundle, &mut origins);
        assert!(sum.spaces.is_empty() && b.same_but_for_page_news(&sorted) && sum.already == 3 && sum.removed == 0, "{sum:?}");

        // Removed: a folder, the tab, the pin and the archive.
        let of = |b: &Browser, title: &str| *b.tabs.iter().find(|(_, t)| t.title == title).unwrap().0;
        for title in ["bills", "tab", "pin", "away"] {
            let id = of(&b, title);
            b.close_tab(id).unwrap();
        }
        let less = b.clone();
        let (sum, _) = apply_import(&mut b, first, &bundle, &mut origins);
        assert!(sum.spaces.is_empty() && b.same_but_for_page_news(&less), "{sum:?}");
        assert_eq!((sum.already, sum.removed), (2, 3), "a closed tab is nothing to speak of");
        let (sum, _) = apply_import(&mut b, first, &again, &mut origins);
        assert_eq!((sum.pinned_added, sum.bookmarks_added, sum.tabs_added, sum.archived_added, sum.removed), (1, 1, 0, 1, 0));

        // A page that came as a tab still comes as a bookmark, once there is one.
        let marked = ImportBundle { home: ImportedSpace { bookmarks: vec![folder("tab")], ..bundle.home.clone() }, ..bundle.clone() };
        assert_eq!(apply_import(&mut b, first, &marked, &mut origins).0.bookmarks_added, 1);
        let id = b.space(first).unwrap().folders.iter().find(|f| f.name == "tab").unwrap().id;
        b.remove_folder_and_tabs(first, id).unwrap();

        // Its Space gone, and what was in it: only what is not elsewhere comes.
        b.close_space(first).unwrap();
        let (sum, _) = apply_import(&mut b, work, &bundle, &mut origins);
        assert_eq!((sum.pinned_added, sum.tabs_added, sum.bookmarks_added, sum.removed), (1, 1, 1, 0), "bills was brought back to the Space that went");
    }

    /// Arc's old bookmarks go with its first Space; when its Spaces could not be read, where they went
    /// then is where they stay.
    #[test]
    fn old_bookmarks_stay_where_they_went() {
        let old = vec![ImportedBookmark { folder: Some("Old".into()), ..link("old") }];
        let home = ImportedSpace { source: "arc/Default".into(), ..Default::default() };
        let whole = ImportBundle {
            home: home.clone(),
            old: old.clone(),
            spaces: vec![ImportedSpace { source: "arc/1".into(), name: "Studio".into(), kept: vec![link("k")], ..Default::default() }],
            ..Default::default()
        };
        let mut b = Browser::new_profile();
        let first = b.active_space;
        let (sum, _) = apply_import(&mut b, first, &whole, &mut Origins::default());
        assert_eq!((b.spaces[0].name.as_str(), b.spaces[0].folders.len(), sum.spaces.len(), sum.spaces[0].links), ("Studio", 1, 1, 2));

        let broken = ImportBundle { home: ImportedSpace { bookmarks: old, ..home }, ..Default::default() };
        let (mut b, mut origins) = (Browser::new_profile(), Origins::default());
        apply_import(&mut b, first, &broken, &mut origins);
        apply_import(&mut b, first, &whole, &mut origins);
        let has: Vec<_> = b.spaces.iter().map(|s| (s.name.as_str(), s.folders.len())).collect();
        assert_eq!(has, [("Personal", 1), ("Work", 0), ("Studio", 0)]);
        // One more since: beside the others.
        let more = ImportBundle { old: vec![ImportedBookmark { folder: Some("Newer".into()), ..link("newer") }], ..whole };
        apply_import(&mut b, first, &more, &mut origins);
        assert_eq!(b.spaces.iter().map(|s| s.folders.len()).collect::<Vec<_>>(), [2, 0, 0]);
        // And sorted into another Space, they come no second time.
        let newer = b.spaces[0].folders.iter().find(|f| f.name == "Newer").unwrap().id;
        let (id, work) = (newer, b.spaces[1].id);
        b.move_folder_to_space(id, work).unwrap();
        assert_eq!(apply_import(&mut b, first, &more, &mut origins).0.spaces, []);
    }

    /// Whatever a person does between two move ins, in any order: every link of the browser is here
    /// afterwards, and a move in right after another, or after things that took nothing away, brings nothing.
    #[test]
    fn any_order_of_steps_loses_nothing_and_brings_nothing_twice() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut roll = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let folder = |n: String| ImportedBookmark { folder: Some(n.clone()), ..link(&n) };
        let home: Vec<_> = (0..4).map(|i| folder(format!("h{i}"))).collect();
        let bundle = ImportBundle {
            home: ImportedSpace { source: "chrome/Default".into(), kept: vec![link("loose")], bookmarks: home.clone(), tabs: vec![open("tab")], ..Default::default() },
            spaces: (0..2)
                .map(|i| ImportedSpace { source: format!("chrome/P{i}"), name: ["Work", "Client"][i].into(), pins: vec![link(&format!("pin{i}")), link("both")], bookmarks: vec![folder(format!("s{i}")), folder("shared".into())], ..Default::default() })
                .collect(),
            ..Default::default()
        };
        let all: Vec<String> = ["loose", "tab", "pin0", "pin1", "s0", "s1", "both", "shared", "h0", "h1", "h2", "h3"].map(|u| key_of(&link(u).url)).into();
        for round in 0..600 {
            let (mut b, mut origins) = (Browser::new_profile(), Origins::default());
            let (mut settled, mut removed, mut by_hand, mut touched) = (false, false, false, false);
            let mut steps = Vec::new();
            for _ in 0..10 {
                let spaces: Vec<SpaceId> = b.spaces.iter().map(|s| s.id).collect();
                let any = spaces[roll(spaces.len())];
                let step = roll(9);
                steps.push(step);
                match step {
                    0..=2 => {
                        // As the page does when the person picks nothing.
                        let into = origins.space(&b, "chrome/Default").unwrap_or(b.active_space);
                        let was = b.clone();
                        let (sum, _) = apply_import(&mut b, into, &bundle, &mut origins);
                        let here: HashSet<String> = b.tabs.values().map(|t| key_of(t.original_url())).collect();
                        assert!(removed || all.iter().all(|u| here.contains(u)), "round {round} {steps:?}: something is missing");
                        if !by_hand {
                            let most = |u: &str| if u.contains("both") || u.contains("shared") { 2 } else { 1 };
                            assert!(all.iter().all(|u| b.tabs.values().filter(|t| key_of(t.original_url()) == *u).count() <= most(u)), "round {round} {steps:?}: something is here twice");
                        }
                        if settled {
                            assert!(sum.spaces.is_empty() && b.same_but_for_page_news(&was), "round {round} {steps:?}: something came twice: {sum:?}");
                        }
                        // Nothing sorted or thrown away one by one: each Space is whole, one that was deleted too.
                        if !touched {
                            for from in &bundle.spaces {
                                let sp = b.space(origins.space(&b, &from.source).unwrap()).unwrap();
                                let has: HashSet<String> = sp.ordered().map(|id| key_of(b.tab(id).unwrap().original_url())).collect();
                                assert!(from.pins.iter().chain(&from.bookmarks).all(|l| has.contains(&key_of(&l.url))), "round {round} {steps:?}: {} is not whole", from.name);
                            }
                        }
                        assert_eq!(b.check(), Vec::<String>::new());
                        settled = true;
                    }
                    3 => {
                        let preview = crate::bookmark_import::group_bookmarks(vec![home[roll(4)].clone()]);
                        crate::bookmark_import::apply_bookmark_import(&mut b, any, "Chrome", &preview).unwrap();
                        origins.brought_by_hand("chrome/Default", preview.folders[0].bookmarks.iter().map(|l| l.url.as_str()));
                        by_hand = true;
                    }
                    4 => b.rename_space(any, &format!("Named {}", roll(1000))).unwrap(),
                    5 => {
                        let (old, new) = b.renew_jar(any).unwrap();
                        origins.jar_renewed(old, new);
                    }
                    6 => {
                        // Sorts a folder into another Space.
                        if let Some(f) = b.spaces.iter().flat_map(|s| &s.folders).map(|f| f.id).nth(roll(8)) {
                            let _ = b.move_folder_to_space(f, any);
                            touched = true;
                        }
                    }
                    7 => {
                        // Throws something away.
                        if let Some(&id) = b.tabs.keys().nth(roll(12)) {
                            b.close_tab(id).unwrap();
                            (removed, touched) = (true, true);
                        }
                    }
                    _ => {
                        if b.spaces.len() > 1 && roll(3) == 0 {
                            // With all that was sorted into it.
                            let _ = b.close_space(any);
                            (settled, removed) = (false, true);
                        } else {
                            b.switch_space(any).unwrap();
                        }
                    }
                }
            }
        }
    }

    /// Links kept in another Space already, that no import noted: an earlier import stays where it is, a
    /// site or two in common come all the same, and the person can say otherwise. Pages in private
    /// browsing count for nothing.
    #[test]
    fn links_that_are_kept_elsewhere_are_said_and_an_earlier_import_is_not_repeated() {
        let folder = |n: String| ImportedBookmark { folder: Some(n.clone()), ..link(&n) };
        let links: Vec<_> = (0..6).map(|i| folder(format!("l{i}"))).collect();
        let chrome = ImportBundle { home: ImportedSpace { source: "chrome/Default".into(), bookmarks: links.clone(), ..Default::default() }, ..Default::default() };
        let arc = ImportBundle {
            home: ImportedSpace { source: "arc/Default".into(), ..Default::default() },
            spaces: vec![ImportedSpace { source: "arc/1".into(), name: "Studio".into(), pins: vec![link("pin")], bookmarks: links.clone(), ..Default::default() }],
            ..Default::default()
        };
        // `n` of them are in Work, as 0.8.0 brought them: with nothing noted.
        let with = |n: usize| {
            let mut b = Browser::new_profile();
            let work = b.spaces[1].id;
            if n > 0 {
                crate::bookmark_import::apply_bookmark_import(&mut b, work, "Chrome", &crate::bookmark_import::group_bookmarks(links[..n].to_vec())).unwrap();
            }
            b
        };
        let run = |n: usize, bundle: &ImportBundle, copies: Option<bool>| {
            let mut b = with(n);
            let first = b.active_space;
            let sum = apply(&mut b, first, &ImportBundle { copies, ..bundle.clone() }).0;
            (sum.bookmarks_added, sum.elsewhere, sum.elsewhere_stay, sum.already)
        };
        assert_eq!(run(6, &chrome, None), (0, 6, true, 0), "all of them: brought before");
        assert_eq!(run(4, &chrome, None), (2, 4, true, 0), "most of them");
        assert_eq!(run(2, &chrome, None), (6, 2, false, 0), "two sites in common");
        assert_eq!(run(0, &chrome, None), (6, 0, false, 0));
        assert_eq!((run(6, &chrome, Some(true)), run(2, &chrome, Some(false))), ((6, 6, false, 0), (4, 2, true, 0)), "as the person says");
        assert_eq!(run(6, &arc, None), (6, 6, false, 0), "no older Lointain brought the links of Arc's Spaces");
        assert_eq!(run(6, &arc, Some(false)), (0, 6, true, 0));
        let small = ImportBundle { home: ImportedSpace { bookmarks: links[..2].to_vec(), ..chrome.home.clone() }, ..Default::default() };
        assert_eq!(run(2, &small, None), (2, 2, false, 0), "a browser with two bookmarks says nothing by them");

        // Arc's folders brought by hand are noted under its profile, however few they are.
        let mut b = with(1);
        let (first, mut origins) = (b.active_space, Origins::default());
        origins.brought_as_list("arc/Default", ["https://l0.example/"]);
        let (sum, _) = apply_import(&mut b, first, &arc, &mut origins);
        assert_eq!((sum.bookmarks_added, sum.elsewhere, sum.elsewhere_stay, sum.elsewhere_in), (5, 1, true, vec!["Work".to_string()]));
        // What stayed out can still be asked for, now or the next time.
        let (sum, _) = apply_import(&mut b, first, &arc, &mut origins);
        assert_eq!((sum.bookmarks_added, sum.elsewhere, sum.elsewhere_stay), (0, 1, true));
        let (sum, _) = apply_import(&mut b, first, &ImportBundle { copies: Some(true), ..arc.clone() }, &mut origins);
        assert_eq!((sum.bookmarks_added, sum.elsewhere_stay), (1, false));

        // The same links in two browsers: each brings its own, in either order.
        for order in [[&chrome, &arc], [&arc, &chrome]] {
            let (mut b, mut origins) = (Browser::new_profile(), Origins::default());
            // Arc takes the unused first Space over.
            let into = |b: &Browser, bundle: &ImportBundle| b.spaces[usize::from(bundle.spaces.is_empty())].id;
            for bundle in order {
                let to = into(&b, bundle);
                assert_eq!(apply_import(&mut b, to, bundle, &mut origins).0.bookmarks_added, 6);
            }
            for bundle in order {
                let to = into(&b, bundle);
                assert_eq!(apply_import(&mut b, to, bundle, &mut origins).0.spaces, [], "and once");
            }
        }

        let mut b = with(0);
        let first = b.active_space;
        let (private, _) = b.open_private("Private");
        for l in &links {
            b.new_tab(private, &l.url).unwrap();
        }
        let mut origins = Origins::default();
        origins.brought_by_hand("chrome/Default", links.iter().map(|l| l.url.as_str()));
        let (sum, _) = apply_import(&mut b, first, &chrome, &mut origins);
        assert_eq!((sum.bookmarks_added, sum.elsewhere), (6, 0));
    }

    /// 0.8.0 made Spaces of Search Browser's and noted nothing: they are the same ones still.
    #[test]
    fn a_space_an_older_lointain_made_is_known_by_what_it_holds() {
        let pins = |n: usize| (0..n).map(|i| link(&format!("p{i}"))).collect::<Vec<_>>();
        let work = |n: usize| ImportedSpace { source: "search/w".into(), name: "Work".into(), pins: pins(n), ..Default::default() };
        let bundle = |n: usize| ImportBundle { spaces: vec![work(n)], ..Default::default() };
        let mut b = Browser::new("Personal");
        let first = b.active_space;
        b.new_tab(first, "https://mine.example/").unwrap();
        apply(&mut b, first, &bundle(2));
        let once = b.clone();
        assert_eq!(apply(&mut b, first, &bundle(3)).0.pinned_added, 1, "only the new one, in the same Space");
        assert_eq!(b.spaces.len(), once.spaces.len());
        // One of three in common is no reason to think so.
        let mut b = Browser::new("Personal");
        b.new_tab(first, "https://mine.example/").unwrap();
        apply(&mut b, first, &bundle(1));
        apply(&mut b, first, &bundle(3));
        assert_eq!(b.spaces.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Personal", "Work", "Work 2"]);

        let nameless = |n: usize| ImportedSpace { pins: pins(n), ..Default::default() };
        let none = Origins::default();
        assert_eq!((space_like(&once, &nameless(2), &none), space_like(&once, &nameless(0), &none)), (None, None), "two sites say nothing");
        apply(&mut b, first, &ImportBundle { home: nameless(3), ..Default::default() });
        let like = space_like(&b, &nameless(3), &none).unwrap();
        // Unless it is another browser's.
        let mut origins = Origins::default();
        origins.went(&b, "arc/1", like);
        assert_ne!(space_like(&b, &nameless(3), &origins), Some(like));
    }

    /// Arc shows a favorite over each of its Spaces, and two Spaces, profiles or browsers may keep the same
    /// page: each has its own. One Space let go of comes back whole; one pin removed is said; and looking
    /// again when nothing changed finds nothing.
    #[test]
    fn what_two_spaces_share_is_each_ones_own() {
        let folder = |n: &str| ImportedBookmark { folder: Some(n.into()), ..link(n) };
        let space = |n: &str| ImportedSpace { source: format!("arc/{n}"), name: n.into(), pins: vec![link("mail"), link("cal")], bookmarks: vec![folder("docs"), folder(n)], ..Default::default() };
        let arc = ImportBundle { home: ImportedSpace { source: "arc/Default".into(), ..Default::default() }, spaces: vec![space("Studio"), space("Kitchen")], ..Default::default() };
        let chrome = ImportBundle { home: ImportedSpace { source: "chrome/Default".into(), bookmarks: vec![folder("docs"), folder("Kitchen"), folder("Studio")], ..Default::default() }, ..Default::default() };
        let holds = |b: &Browser, n: &str| {
            let sp = b.spaces.iter().find(|s| s.name == n).unwrap();
            (sp.pinned.len(), sp.folders.len())
        };
        let id = |b: &Browser, n: &str| b.spaces.iter().find(|s| s.name == n).unwrap().id;
        for chrome_first in [false, true] {
            let (mut b, mut origins) = (Browser::new_profile(), Origins::default());
            let work = b.spaces[1].id;
            let go = |b: &mut Browser, origins: &mut Origins, again: bool| {
                let first = b.spaces[0].id;
                apply_import(b, first, &ImportBundle { again, ..arc.clone() }, origins).0
            };
            if chrome_first {
                apply_import(&mut b, work, &chrome, &mut origins);
            }
            go(&mut b, &mut origins, false);
            assert_eq!((holds(&b, "Studio"), holds(&b, "Kitchen")), ((2, 2), (2, 2)));
            for gone in ["Kitchen", "Studio"] {
                let sp = id(&b, gone);
                b.close_space(sp).unwrap();
                go(&mut b, &mut origins, false);
                assert_eq!((holds(&b, "Studio"), holds(&b, "Kitchen")), ((2, 2), (2, 2)), "{gone} let go of, Chrome first: {chrome_first}");
            }
            let sum = go(&mut b, &mut origins, false);
            assert_eq!((sum.spaces.len(), sum.elsewhere, sum.removed), (0, 0, 0), "nothing changed");

            let pin = b.space(id(&b, "Kitchen")).unwrap().pinned[0];
            b.close_tab(pin).unwrap();
            assert_eq!((go(&mut b, &mut origins, false).removed, holds(&b, "Kitchen").0), (1, 1));
            assert_eq!((go(&mut b, &mut origins, true).removed, holds(&b, "Kitchen").0), (0, 2));
        }

        // Two browsers with one page, in one Space: it is there once, and is neither's loss.
        let (mut b, mut origins) = (Browser::new_profile(), Origins::default());
        let first = b.active_space;
        let of = |n: &str| ImportBundle { home: ImportedSpace { source: format!("{n}/Default"), bookmarks: vec![folder("docs")], ..Default::default() }, ..Default::default() };
        let mut go = |n: &str| apply_import(&mut b, first, &of(n), &mut origins).0;
        assert_eq!((go("chrome").bookmarks_added, go("firefox").bookmarks_added), (1, 0));
        assert_eq!((go("chrome").removed, go("firefox").removed), (0, 0));

        // Two profiles of one browser: the second, made later, and a folder new in it, come whole.
        let me = ImportedSpace { source: "chrome/Default".into(), bookmarks: vec![folder("a"), folder("b"), folder("c")], ..Default::default() };
        let work = |n: &[&str]| ImportedSpace { source: "chrome/P1".into(), name: "Office".into(), bookmarks: n.iter().map(|n| folder(n)).collect(), ..Default::default() };
        let (mut b, mut origins) = (Browser::new_profile(), Origins::default());
        let first = b.active_space;
        origins.brought_by_hand("chrome/Default", ["https://a.example/"]);
        for (spaces, came) in [(vec![], 3), (vec![work(&["a", "b"])], 2), (vec![work(&["a", "b", "c"])], 1), (vec![work(&["a", "b", "c"])], 0)] {
            let sum = apply_import(&mut b, first, &ImportBundle { home: me.clone(), spaces, ..Default::default() }, &mut origins).0;
            assert_eq!((sum.bookmarks_added, sum.elsewhere_stay), (came, false));
        }
    }
}
