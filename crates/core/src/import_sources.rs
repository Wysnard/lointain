//! What other browsers keep outside their bookmarks: Arc's sidebar, the windows of Chrome and Brave,
//! Firefox's session and containers. Each is read into the Lointain feature that does the same
//! ([`ImportedSpace`]). Pure: `crates/app/src/migrate.rs` finds and reads the files.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::Value;

use crate::import::{distinct_name, ImportedBookmark, ImportedGroup, ImportedSpace, ImportedSplit, ImportedTab, is_importable_url, label_folders};
use crate::model::SpaceColor;
use crate::theme::space_palette_index;

/// A palette colour by name.
fn palette(name: &str) -> Option<SpaceColor> {
    space_palette_index(name).map(SpaceColor::Palette)
}

fn words<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

/// `(title, url)` when the page can be opened here.
fn page(title: &str, url: &str) -> Option<ImportedTab> {
    is_importable_url(url).then(|| ImportedTab { title: title.trim().to_string(), url: url.trim().to_string() })
}

// ---- Arc ----------------------------------------------------------------------------------------

/// The deepest folder in a folder that is followed: a sidebar never comes near it, a broken file may.
const DEEPEST: usize = 32;

/// How many of Arc's auto-archived tabs are brought, the newest first.
pub const ARC_ARCHIVE_LIMIT: usize = 200;

/// Reads Arc's `StorableSidebar.json`. Each Arc Space is a Space with its name and colour; the
/// favorites, which Arc shows over every Space of a profile, are pins of each of those Spaces; pinned
/// tabs are kept links, pinned folders kept folders, the tabs of today tabs, and a split a split.
pub fn parse_arc_sidebar(src: &str) -> Result<Vec<ImportedSpace>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Arc sidebar JSON: {e}"))?;
    let containers = root
        .pointer("/sidebar/containers")
        .and_then(Value::as_array)
        .ok_or("Invalid Arc sidebar JSON: no containers")?;
    let mut out = Vec::new();
    for c in containers {
        let list = |key: &str| c.get(key).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        // Ids and objects take turns in the lists; the objects hold their id too.
        let items: HashMap<&str, &Value> = list("items").iter().filter_map(|i| Some((i.get("id")?.as_str()?, i))).collect();
        let favorites: Vec<(String, &str)> = pairs(list("topAppsContainerIDs")).into_iter().map(|(of, id)| (arc_profile(of), id)).collect();
        for space in list("spaces").iter().filter(|s| s.is_object()) {
            let title = words(space, "title");
            let mut to = ImportedSpace {
                source: words(space, "id").to_string(),
                name: if title.is_empty() { format!("Space {}", out.len() + 1) } else { title.to_string() },
                colour: arc_colour(space),
                ..Default::default()
            };
            let profile = arc_profile(space.get("profile").unwrap_or(&Value::Null));
            let first_of_profile = !out.iter().any(|s: &(String, ImportedSpace)| s.0 == profile);
            for (_, id) in favorites.iter().filter(|(of, _)| *of == profile) {
                let mut found = ArcWalk::default();
                found.walk(&items, id, &mut vec![], &mut HashSet::new(), 0);
                // The same favorites stand in each Space: counted once.
                to.left_out += if first_of_profile { found.left_out } else { 0 };
                to.pins.extend(found.links.into_iter().map(|(title, url, _)| ImportedBookmark { title, url, folder: None }));
            }
            let mut held = pairs(space.get("containerIDs").and_then(Value::as_array).map_or(&[][..], Vec::as_slice));
            if held.is_empty() {
                held = pairs(space.get("newContainerIDs").and_then(Value::as_array).map_or(&[][..], Vec::as_slice));
            }
            for (kind, id) in held {
                let is = |name: &str| kind.as_str() == Some(name) || kind.get(name).is_some();
                let mut found = ArcWalk::default();
                found.walk(&items, id, &mut vec![], &mut HashSet::new(), 0);
                if is("pinned") {
                    to.left_out += found.left_out;
                    let (loose, foldered): (Vec<_>, Vec<_>) = found.links.into_iter().partition(|(_, _, path)| path.is_empty());
                    to.kept.extend(loose.into_iter().map(|(title, url, _)| ImportedBookmark { title, url, folder: None }));
                    to.bookmarks.extend(label_folders(foldered));
                } else if is("unpinned") {
                    let mut groups: Vec<ImportedGroup> = Vec::new();
                    for link in label_folders(found.links) {
                        let tab = ImportedTab { title: link.title, url: link.url };
                        match link.folder {
                            None => to.tabs.push(tab),
                            Some(name) => match groups.iter_mut().find(|g| g.name == name) {
                                Some(g) => g.tabs.push(tab),
                                None => groups.push(ImportedGroup { name, colour: None, tabs: vec![tab] }),
                            },
                        }
                    }
                    to.groups.extend(groups);
                }
                to.splits.extend(found.splits);
            }
            out.push((profile, to));
        }
    }
    Ok(out.into_iter().map(|(_, space)| space).collect())
}

/// `[key, id, key, id]`, as Arc writes its maps.
fn pairs(list: &[Value]) -> Vec<(&Value, &str)> {
    list.chunks_exact(2).filter_map(|p| Some((&p[0], p[1].as_str()?))).collect()
}

/// The folder of an Arc profile under `User Data`: `{"default":true}`, or
/// `{"custom":{"_0":{"directoryBasename":"Profile 1",…}}}`.
fn arc_profile(v: &Value) -> String {
    v.pointer("/custom/_0/directoryBasename").and_then(Value::as_str).unwrap_or("Default").to_string()
}

/// The middle tone of the Space's theme. Arc's numbers go a little past 0 and 1 (extended sRGB).
fn arc_colour(space: &Value) -> Option<SpaceColor> {
    let tone = space.pointer("/customInfo/windowTheme/primaryColorPalette/midTone")?;
    let part = |k: &str| tone.get(k).and_then(Value::as_f64).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Some(SpaceColor::Own(format!("#{:02x}{:02x}{:02x}", part("red")?, part("green")?, part("blue")?)))
}

#[derive(Default)]
struct ArcWalk {
    /// Title, address and the folders it is in.
    links: Vec<(String, String, Vec<String>)>,
    splits: Vec<ImportedSplit>,
    /// Links that are no web pages.
    left_out: usize,
    seen: HashSet<String>,
}

impl ArcWalk {
    fn walk(&mut self, items: &HashMap<&str, &Value>, id: &str, path: &mut Vec<String>, names: &mut HashSet<String>, depth: usize) {
        let Some(item) = items.get(id) else { return };
        if depth > DEEPEST || !self.seen.insert(id.to_string()) {
            return;
        }
        let data = item.get("data").unwrap_or(&Value::Null);
        let named = words(item, "title");
        if let Some(tab) = data.get("tab") {
            // A name the person gave the tab comes before the page's own.
            let title = if named.is_empty() { words(tab, "savedTitle") } else { named };
            if let Some(p) = page(title, words(tab, "savedURL")) {
                self.links.push((p.title, p.url, path.clone()));
            } else {
                self.left_out += usize::from(!words(tab, "savedURL").is_empty());
            }
            return;
        }
        let folder = data.get("list").is_some();
        if folder {
            path.push(distinct_name(names, if named.is_empty() { "Folder" } else { named }));
        }
        let before = self.links.len();
        let mut inside = HashSet::new();
        for child in item.get("childrenIds").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            self.walk(items, child, path, if folder { &mut inside } else { names }, depth + 1);
        }
        if folder {
            path.pop();
        }
        // Lointain shows two pages at once: the first two of a wider split, and the rest as tabs.
        if let Some(split) = data.get("splitView")
            && let [a, b, ..] = &self.links[before..]
        {
            let stacked = split.get("layoutOrientation").is_some_and(|o| o.as_str() == Some("vertical") || o.get("vertical").is_some());
            self.splits.push(ImportedSplit { a: a.1.clone(), b: b.1.clone(), stacked });
        }
    }
}

/// Reads Arc's `StorableArchiveItems.json`: the tabs it put away by itself, newest first.
pub fn parse_arc_archive(src: &str, limit: usize) -> Result<Vec<ImportedTab>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Arc archive JSON: {e}"))?;
    let items = root.get("items").and_then(Value::as_array).ok_or("Invalid Arc archive JSON: no items")?;
    let mut found: Vec<(f64, ImportedTab)> = items
        .iter()
        .filter_map(|i| {
            let item = i.get("sidebarItem")?;
            let tab = item.pointer("/data/tab")?;
            let named = words(item, "title");
            let tab = page(if named.is_empty() { words(tab, "savedTitle") } else { named }, words(tab, "savedURL"))?;
            Some((i.get("archivedAt").and_then(Value::as_f64).unwrap_or(0.0), tab))
        })
        .collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut seen = HashSet::new();
    Ok(found.into_iter().map(|(_, t)| t).filter(|t| seen.insert(t.url.clone())).take(limit).collect())
}

// ---- Chrome and Brave ---------------------------------------------------------------------------

/// A profile of `Local State`: its folder, its name and its colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChromiumProfile {
    pub dir: String,
    pub name: String,
    pub colour: Option<SpaceColor>,
}

/// The profiles of Chromium's `Local State`, the first one made first: an order that does not change
/// with use, so that a second import puts each where the first did.
pub fn parse_chromium_profiles(src: &str) -> Result<Vec<ChromiumProfile>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid Local State JSON: {e}"))?;
    let mut out: Vec<ChromiumProfile> = root
        .pointer("/profile/info_cache")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        // A folder of the browser's own, never a path out of it.
        .filter(|(dir, _)| !dir.is_empty() && !dir.contains(['/', '\\']) && !dir.starts_with('.'))
        .map(|(dir, info)| {
            let name = words(info, "name");
            // Written as a signed `0xAARRGGBB`.
            let colour = info.get("profile_color_seed").and_then(Value::as_i64).map(|c| SpaceColor::Own(format!("#{:06x}", c & 0xff_ffff)));
            ChromiumProfile { dir: dir.clone(), name: if name.is_empty() { dir.clone() } else { name.to_string() }, colour }
        })
        .collect();
    out.sort_by_key(|p| match p.dir.strip_prefix("Profile ").and_then(|n| n.parse::<u32>().ok()) {
        _ if p.dir == "Default" => 0,
        Some(n) => n.saturating_add(1),
        None => u32::MAX,
    });
    Ok(out)
}

/// One record of a session file at a time, little-endian.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    /// The bytes of a string of `n` units, `unit` bytes each, padded to four.
    fn units(&mut self, unit: usize) -> Option<&'a [u8]> {
        let n = usize::try_from(self.i32()?).ok()?.checked_mul(unit)?;
        let s = self.take(n)?;
        self.take(n.wrapping_neg() % 4)?;
        Some(s)
    }
    fn string(&mut self) -> Option<String> {
        Some(String::from_utf8_lossy(self.units(1)?).into_owned())
    }
    fn string16(&mut self) -> Option<String> {
        let wide: Vec<u16> = self.units(2)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some(String::from_utf16_lossy(&wide))
    }
}

type Token = (u64, u64);

#[derive(Default)]
struct WindowTab {
    window: i32,
    place: i32,
    pinned: bool,
    group: Option<Token>,
    split: Option<Token>,
    at: i32,
    pages: BTreeMap<i32, (String, String)>,
}

impl WindowTab {
    /// Entries `from..from + count` of its back and forward list are gone, and the later ones move up.
    fn prune(&mut self, from: i32, count: i32) {
        let end = from.saturating_add(count);
        if self.at >= end {
            self.at -= count;
        } else if self.at >= from {
            self.at = from - 1;
        }
        self.pages = std::mem::take(&mut self.pages)
            .into_iter()
            .filter(|(i, _)| *i < from || *i >= end)
            .map(|(i, p)| (if i >= end { i - count } else { i }, p))
            .collect();
    }
    fn shown(&self) -> Option<ImportedTab> {
        let (_, (url, title)) = self.pages.range(self.at..).next().or_else(|| self.pages.last_key_value())?;
        page(title, url)
    }
}

/// Reads a `Sessions/Session_*` file of Chrome or Brave: a log of what happened to the windows
/// (`components/sessions/core/session_service_commands.cc`). Pinned tabs are pins, tab groups
/// folders with their name and colour, split tabs splits, and the rest tabs. Only ordinary
/// windows count, not pop-ups or apps. A file cut short, as an open browser may leave it, counts up to there.
pub fn parse_chromium_session(src: &[u8]) -> Result<ImportedSpace, String> {
    let mut file = Bytes(src);
    if file.take(4) != Some(b"SNSS") {
        return Err("not a Chromium session".into());
    }
    // 1 is the older form of 3. 5 is encrypted with a key of the browser's own.
    match file.i32() {
        Some(1 | 3) => {}
        v => return Err(format!("a Chromium session of a kind that cannot be read ({v:?})")),
    }
    let mut tabs: BTreeMap<i32, WindowTab> = BTreeMap::new();
    let mut kinds: BTreeMap<i32, i32> = BTreeMap::new();
    let mut closed: HashSet<i32> = HashSet::new();
    let mut groups: HashMap<Token, (String, i32)> = HashMap::new();
    let mut stacked: HashSet<Token> = HashSet::new();
    while let Some(size) = file.take(2) {
        let size = usize::from(u16::from_le_bytes([size[0], size[1]]));
        let Some([id, body @ ..]) = file.take(size) else { break };
        // A record that does not read is left out, as is one of a kind not known here.
        let _ = (|| {
            let mut b = Bytes(body);
            match id {
                0 => {
                    let window = b.i32()?;
                    tabs.entry(b.i32()?).or_default().window = window;
                }
                2 => {
                    let (tab, place) = (b.i32()?, b.i32()?);
                    tabs.entry(tab).or_default().place = place;
                }
                5 => {
                    let tab = tabs.entry(b.i32()?).or_default();
                    let from = b.i32()?;
                    tab.pages.retain(|i, _| *i < from);
                }
                6 => {
                    b.i32()?; // the size of what follows
                    let (tab, index) = (b.i32()?, b.i32()?);
                    let (url, title) = (b.string()?, b.string16()?);
                    tabs.entry(tab).or_default().pages.insert(index, (url, title));
                }
                7 => {
                    let (tab, at) = (b.i32()?, b.i32()?);
                    tabs.entry(tab).or_default().at = at;
                }
                9 => {
                    let window = b.i32()?;
                    kinds.insert(window, b.i32()?);
                }
                11 => {
                    let (tab, count) = (b.i32()?, b.i32()?);
                    if count > 0 {
                        tabs.entry(tab).or_default().prune(0, count);
                    }
                }
                12 => {
                    let tab = b.i32()?;
                    tabs.entry(tab).or_default().pinned = b.take(1)? != [0];
                }
                16 => drop(tabs.remove(&b.i32()?)),
                17 => drop(closed.insert(b.i32()?)),
                24 => {
                    let (tab, from, count) = (b.i32()?, b.i32()?, b.i32()?);
                    if from >= 0 && count > 0 {
                        tabs.entry(tab).or_default().prune(from, count);
                    }
                }
                25 | 36 => {
                    let tab = b.i32()?;
                    b.take(4)?; // padding
                    let token = (b.u64()?, b.u64()?);
                    let of = (b.take(1)? != [0]).then_some(token);
                    let tab = tabs.entry(tab).or_default();
                    *(if *id == 25 { &mut tab.group } else { &mut tab.split }) = of;
                }
                27 => {
                    b.i32()?;
                    let token = (b.u64()?, b.u64()?);
                    groups.insert(token, (b.string16()?, b.i32()?));
                }
                37 => {
                    b.i32()?;
                    let token = (b.u64()?, b.u64()?);
                    b.u64()?; // the share
                    // Chromium names the way the divider runs.
                    if b.string()? == "Horizontal" {
                        stacked.insert(token);
                    } else {
                        stacked.remove(&token);
                    }
                }
                _ => {}
            }
            Some(())
        })();
    }

    let mut open: Vec<&WindowTab> =
        tabs.values().filter(|t| !closed.contains(&t.window) && kinds.get(&t.window).is_none_or(|k| *k == 0)).collect();
    open.sort_by_key(|t| (t.window, t.place));
    let mut to = Gather::default();
    for tab in open {
        let Some(p) = tab.shown() else { continue };
        let group = tab.group.map(|g| {
            let (name, colour) = groups.get(&g).cloned().unwrap_or_default();
            (g, name, chromium_group_colour(colour))
        });
        to.tab(p, tab.pinned, group, tab.split.map(|s| (s, stacked.contains(&s))));
    }
    Ok(to.done())
}

/// `tab_groups::TabGroupColorId`, as the nearest colour of the palette.
fn chromium_group_colour(id: i32) -> Option<SpaceColor> {
    let name = match id {
        1 | 7 => "Blue",
        2 | 5 => "Pink",
        3 | 8 => "Sand",
        4 => "Green",
        6 => "Lilac",
        _ => "Grey",
    };
    palette(name)
}

/// Tabs as they come, put where they belong.
struct Gather<K> {
    space: ImportedSpace,
    groups: Vec<K>,
    halves: Vec<(K, String)>,
}

impl<K> Default for Gather<K> {
    fn default() -> Self {
        Gather { space: ImportedSpace::default(), groups: vec![], halves: vec![] }
    }
}

impl<K: PartialEq> Gather<K> {
    fn tab(&mut self, tab: ImportedTab, pinned: bool, group: Option<(K, String, Option<SpaceColor>)>, split: Option<(K, bool)>) {
        if let Some((key, stacked)) = split {
            match self.halves.iter().position(|(k, _)| *k == key) {
                Some(i) => {
                    let (_, a) = self.halves.swap_remove(i);
                    self.space.splits.push(ImportedSplit { a, b: tab.url.clone(), stacked });
                }
                None => self.halves.push((key, tab.url.clone())),
            }
        }
        if pinned {
            self.space.pins.push(ImportedBookmark { title: tab.title, url: tab.url, folder: None });
        } else if let Some((key, name, colour)) = group {
            let at = self.groups.iter().position(|k| *k == key).unwrap_or_else(|| {
                self.groups.push(key);
                let name = if name.trim().is_empty() { "Tab group".into() } else { name.trim().to_string() };
                self.space.groups.push(ImportedGroup { name, colour, tabs: vec![] });
                self.groups.len() - 1
            });
            self.space.groups[at].tabs.push(tab);
        } else {
            self.space.tabs.push(tab);
        }
    }
    fn done(self) -> ImportedSpace {
        self.space
    }
}

// ---- Firefox ------------------------------------------------------------------------------------

/// The largest session unpacked: far past a real one, and what a broken file can ask for at most.
const LARGEST_SESSION: usize = 256 * 1024 * 1024;

/// Unpacks a `.jsonlz4` file of Firefox: `mozLz40\0`, the size, and one LZ4 block.
pub fn unpack_mozlz4(src: &[u8]) -> Result<Vec<u8>, String> {
    let broken = || "a Firefox session that is cut short or broken".to_string();
    let mut b = Bytes(src);
    if b.take(8) != Some(b"mozLz40\0") {
        return Err("not a Firefox session".into());
    }
    let size = b.i32().ok_or_else(broken)? as u32 as usize;
    if size > LARGEST_SESSION {
        return Err("a Firefox session too large to read".into());
    }
    // A length of 15 goes on in the bytes that follow, while they are 255.
    fn length(b: &mut Bytes, nibble: u8) -> Option<usize> {
        let mut n = usize::from(nibble);
        if nibble == 15 {
            loop {
                let more = b.take(1)?[0];
                n += usize::from(more);
                if more != 255 {
                    break;
                }
            }
        }
        Some(n)
    }
    let mut out: Vec<u8> = Vec::new();
    let mut step = || -> Option<bool> {
        let token = b.take(1)?[0];
        let literal = length(&mut b, token >> 4)?;
        out.extend_from_slice(b.take(literal)?);
        // The last sequence has no match.
        if b.0.is_empty() {
            return Some(false);
        }
        let back = b.take(2)?;
        let back = usize::from(u16::from_le_bytes([back[0], back[1]]));
        let run = length(&mut b, token & 15)? + 4;
        let from = out.len().checked_sub(back).filter(|_| back > 0)?;
        if out.len() + run > size {
            return None;
        }
        // Byte by byte: a match may reach into what it is writing.
        for i in from..from + run {
            out.push(out[i]);
        }
        Some(true)
    };
    while step().ok_or_else(broken)? {}
    if out.len() == size { Ok(out) } else { Err(broken()) }
}

/// Containers of `containers.json` by id: their name and colour.
pub fn parse_firefox_containers(src: &str) -> Result<HashMap<u64, (String, Option<SpaceColor>)>, String> {
    let root: Value = serde_json::from_str(src).map_err(|e| format!("Invalid containers JSON: {e}"))?;
    let list = root.get("identities").and_then(Value::as_array).ok_or("Invalid containers JSON: no identities")?;
    Ok(list
        .iter()
        .filter(|c| c.get("public").and_then(Value::as_bool).unwrap_or(true))
        .filter_map(|c| {
            let id = c.get("userContextId")?.as_u64()?;
            // The four that come with Firefox have a key in place of a name.
            let key = [words(c, "l10nId"), words(c, "l10nID")].concat().to_ascii_lowercase();
            let given = ["Personal", "Work", "Banking", "Shopping"].into_iter().find(|n| key.contains(&n.to_ascii_lowercase()));
            let name = Some(words(c, "name")).filter(|n| !n.is_empty()).or(given)?;
            Some((id, (name.to_string(), firefox_colour(words(c, "color")))))
        })
        .collect())
}

/// A colour of Firefox's containers and tab groups, as the nearest colour of the palette.
fn firefox_colour(name: &str) -> Option<SpaceColor> {
    palette(match name {
        "blue" | "turquoise" | "cyan" => "Blue",
        "green" => "Green",
        "yellow" | "orange" => "Sand",
        "red" | "pink" => "Pink",
        "purple" => "Lilac",
        "gray" | "grey" => "Grey",
        _ => return None,
    })
}

/// The profiles of Firefox's `profiles.ini`: each folder with its name, and the folders that an
/// installed Firefox opens.
pub fn parse_firefox_profiles(src: &str) -> (HashMap<String, String>, Vec<String>) {
    let (mut names, mut opened) = (HashMap::new(), Vec::new());
    let folder = |path: &str| path.strip_prefix("Profiles/").filter(|d| !d.contains('/')).map(str::to_string);
    for section in src.split("\n[") {
        let value = |key: &str| section.lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('=')).map(str::trim);
        if section.trim_start_matches('[').starts_with("Install") {
            opened.extend(value("Default").and_then(folder));
        } else if let (Some(name), Some(dir)) = (value("Name"), value("Path").and_then(folder)) {
            names.insert(dir, name.to_string());
        }
    }
    (names, opened)
}

/// Reads Firefox's session: the open windows. Pinned tabs are pins and tab groups folders. The tabs
/// of a container, which has its own logins as a Space has, are a Space with the container's name.
/// Returns the tabs of no container, and those Spaces.
pub fn parse_firefox_session(
    src: &[u8],
    containers: &HashMap<u64, (String, Option<SpaceColor>)>,
) -> Result<(ImportedSpace, Vec<ImportedSpace>), String> {
    let root: Value = serde_json::from_slice(src).map_err(|e| format!("Invalid Firefox session JSON: {e}"))?;
    let windows = root.get("windows").and_then(Value::as_array).ok_or("Invalid Firefox session JSON: no windows")?;
    // By container; 0 is none, and so is one that is not known.
    let mut spaces: BTreeMap<u64, Gather<String>> = BTreeMap::new();
    for (w, window) in windows.iter().enumerate() {
        if window.get("isPrivate").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let list = |key: &str| window.get(key).and_then(Value::as_array).into_iter().flatten();
        for tab in list("tabs") {
            let pages = tab.get("entries").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
            // Counted from 1.
            let at = tab.get("index").and_then(Value::as_u64).map_or(pages.len(), |i| i as usize).clamp(1, pages.len().max(1)) - 1;
            let Some(p) = pages.get(at).and_then(|e| page(words(e, "title"), words(e, "url"))) else { continue };
            let group = Some(words(tab, "groupId")).filter(|g| !g.is_empty()).map(|id| {
                let g = list("groups").find(|g| words(g, "id") == id).unwrap_or(&Value::Null);
                (format!("{w}/{id}"), words(g, "name").to_string(), firefox_colour(words(g, "color")))
            });
            let container = tab.get("userContextId").and_then(Value::as_u64).filter(|c| containers.contains_key(c)).unwrap_or(0);
            let pinned = tab.get("pinned").and_then(Value::as_bool).unwrap_or(false);
            spaces.entry(container).or_default().tab(p, pinned, group, None);
        }
    }
    let home = spaces.remove(&0).unwrap_or_default().done();
    let others = spaces
        .into_iter()
        .map(|(id, tabs)| {
            let (name, colour) = containers[&id].clone();
            ImportedSpace { source: format!("container {id}"), name, colour, ..tabs.done() }
        })
        .collect();
    Ok((home, others))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(title: &str, url: &str) -> ImportedTab {
        ImportedTab { title: title.into(), url: url.into() }
    }

    #[test]
    fn arcs_sidebar_becomes_spaces_pins_kept_links_folders_tabs_and_splits() {
        let item = |id: &str, title: Value, data: Value, children: &[&str]| serde_json::json!({ "id": id, "title": title, "data": data, "childrenIds": children });
        let link = |id: &str, named: Value, url: &str| item(id, named, serde_json::json!({ "tab": { "savedURL": url, "savedTitle": "Saved" } }), &[]);
        let boxed = |id: &str, children: &[&str]| item(id, Value::Null, serde_json::json!({ "itemContainer": {} }), children);
        let list = serde_json::json!({ "list": {} });
        let src = serde_json::json!({ "sidebar": { "containers": [ { "global": {} }, {
            "topAppsContainerIDs": [{ "default": true }, "top", { "custom": { "_0": { "directoryBasename": "Profile 1" } } }, "top1"],
            "spaces": [
                "s1", { "id": "s1", "title": "Studio", "profile": { "default": true }, "containerIDs": ["unpinned", "u1", "pinned", "p1"],
                    "customInfo": { "windowTheme": { "primaryColorPalette": { "midTone": { "red": 1.06, "green": 0.5, "blue": -0.2, "alpha": 1 } } } } },
                "s2", { "id": "s2", "title": "", "profile": { "custom": { "_0": { "directoryBasename": "Profile 1" } } },
                    "newContainerIDs": [{ "pinned": {} }, "p2", { "unpinned": { "_0": { "shared": {} } } }, "u2"] }
            ],
            "items": [
                "top", boxed("top", &["fav"]), "fav", link("fav", Value::Null, "https://mail.example/"),
                "top1", boxed("top1", &["fav1"]), "fav1", link("fav1", Value::Null, "https://client.example/"),
                "p1", boxed("p1", &["loose", "f1", "ext", "loop"]),
                link("loose", "My name for it".into(), "https://loose.example/"),
                link("ext", Value::Null, "chrome-extension://abc/page.html"),
                item("f1", "Work".into(), list.clone(), &["in1", "f2"]), link("in1", Value::Null, "https://in1.example/"),
                item("f2", "Docs".into(), list.clone(), &["in2"]), link("in2", Value::Null, "https://in2.example/"),
                item("loop", "Loop".into(), list, &["loop", "gone", "inl"]), link("inl", Value::Null, "https://inl.example/"),
                "u1", boxed("u1", &["t1", "sp"]), link("t1", Value::Null, "https://today.example/"),
                item("sp", Value::Null, serde_json::json!({ "splitView": { "layoutOrientation": "horizontal" } }), &["a", "b"]),
                link("a", Value::Null, "https://a.example/"), link("b", Value::Null, "https://b.example/"),
                "p2", boxed("p2", &[]), "u2", boxed("u2", &["t2"]), link("t2", Value::Null, "https://two.example/"),
            ]
        } ] } });
        let spaces = parse_arc_sidebar(&src.to_string()).unwrap();
        assert_eq!(spaces.len(), 2);
        let s = &spaces[0];
        assert_eq!((s.name.as_str(), s.colour.clone()), ("Studio", Some(SpaceColor::Own("#ff8000".into()))));
        assert_eq!(s.pins.iter().map(|p| p.url.as_str()).collect::<Vec<_>>(), ["https://mail.example/"], "only its own profile's favorites");
        assert_eq!(s.kept.iter().map(|k| (k.title.as_str(), k.url.as_str())).collect::<Vec<_>>(), [("My name for it", "https://loose.example/")]);
        let folders: Vec<_> = s.bookmarks.iter().map(|b| (b.folder.as_deref().unwrap(), b.url.as_str())).collect();
        assert_eq!(folders, [("Work", "https://in1.example/"), ("Docs", "https://in2.example/"), ("Loop", "https://inl.example/")], "a folder in itself comes once");
        assert_eq!(s.tabs.iter().map(|t| t.url.as_str()).collect::<Vec<_>>(), ["https://today.example/", "https://a.example/", "https://b.example/"]);
        assert_eq!(s.left_out, 1, "the page of an extension is counted");
        assert_eq!(s.splits, [ImportedSplit { a: "https://a.example/".into(), b: "https://b.example/".into(), stacked: false }]);
        let s = &spaces[1];
        assert_eq!((s.name.as_str(), s.pins[0].url.as_str(), s.tabs[0].url.as_str()), ("Space 2", "https://client.example/", "https://two.example/"));

        assert!(parse_arc_sidebar("{}").is_err() && parse_arc_sidebar("[").is_err());
    }

    #[test]
    fn arcs_archive_comes_newest_first_once_each_and_capped() {
        let one = |at: f64, url: &str| serde_json::json!({ "archivedAt": at, "sidebarItem": { "title": null, "data": { "tab": { "savedURL": url, "savedTitle": "T" } } } });
        let src = serde_json::json!({ "items": ["x", one(1.0, "https://old.example/"), "y", one(3.0, "https://new.example/"), one(2.0, "https://new.example/"), one(2.5, "https://mid.example/")] }).to_string();
        let urls = |n| parse_arc_archive(&src, n).unwrap().into_iter().map(|t| t.url).collect::<Vec<_>>();
        assert_eq!(urls(9), ["https://new.example/", "https://mid.example/", "https://old.example/"]);
        assert_eq!(urls(1), ["https://new.example/"]);
    }

    /// Writes a session file as Chromium does.
    struct Log(Vec<u8>);
    impl Log {
        fn new(version: i32) -> Log {
            Log([b"SNSS".as_slice(), &version.to_le_bytes()].concat())
        }
        fn add(&mut self, id: u8, body: &[u8]) -> &mut Log {
            self.0.extend(((body.len() + 1) as u16).to_le_bytes());
            self.0.push(id);
            self.0.extend(body);
            self
        }
        fn ints(&mut self, id: u8, ints: &[i32]) -> &mut Log {
            self.add(id, &ints.iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<_>>())
        }
        fn page(&mut self, tab: i32, index: i32, url: &str, title: &str) -> &mut Log {
            let mut b = [0i32, tab, index, url.len() as i32].iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<_>>();
            b.extend(url.bytes());
            b.resize(b.len().next_multiple_of(4), 0);
            b.extend(wide(title));
            self.add(6, &b)
        }
        fn token(&mut self, id: u8, tab: i32, token: u64) -> &mut Log {
            let b = [&tab.to_le_bytes()[..], &[0; 4], &0u64.to_le_bytes(), &token.to_le_bytes(), &[u8::from(token > 0)], &[0; 7]].concat();
            self.add(id, &b)
        }
    }
    fn wide(s: &str) -> Vec<u8> {
        let units: Vec<u16> = s.encode_utf16().collect();
        let mut b = (units.len() as i32).to_le_bytes().to_vec();
        b.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        b.resize(b.len().next_multiple_of(4), 0);
        b
    }

    #[test]
    fn a_chromium_window_becomes_pins_folders_splits_and_tabs() {
        let mut log = Log::new(3);
        // Window 1 holds tabs 10 to 16; window 2 is a pop-up, window 3 was closed.
        for (w, t, place) in [(1, 10, 0), (1, 11, 5), (1, 12, 1), (1, 13, 2), (1, 14, 3), (1, 15, 4), (1, 16, 6), (2, 20, 0), (3, 30, 0)] {
            log.ints(0, &[w, t]).ints(2, &[t, place]).page(t, 0, &format!("https://t{t}.example/"), &format!("Tab {t} é"));
        }
        log.ints(9, &[1, 0]).ints(9, &[2, 1]).ints(17, &[3, 0, 0, 0]);
        log.add(12, &[10, 0, 0, 0, 1, 0, 0, 0]);
        log.token(25, 12, 7).token(25, 13, 7).token(25, 14, 7).token(25, 14, 0);
        log.add(27, &[&0i32.to_le_bytes()[..], &0u64.to_le_bytes(), &7u64.to_le_bytes(), &wide("Trip"), &4i32.to_le_bytes()].concat());
        log.token(36, 14, 9).token(36, 15, 9);
        // Tab 11 went on to a second page and back, and its first entries were dropped.
        log.page(11, 1, "https://second.example/", "Second").page(11, 2, "https://third.example/", "Third").ints(7, &[11, 1]).ints(24, &[11, 0, 1]);
        log.ints(16, &[16, 0, 0, 0]);
        log.add(6, &[1, 2, 3]).add(200, &[]);
        let s = parse_chromium_session(&log.0).unwrap();
        assert_eq!(s.pins.iter().map(|p| (p.title.as_str(), p.url.as_str())).collect::<Vec<_>>(), [("Tab 10 é", "https://t10.example/")]);
        assert_eq!(s.groups, [ImportedGroup { name: "Trip".into(), colour: palette("Green"), tabs: vec![tab("Tab 12 é", "https://t12.example/"), tab("Tab 13 é", "https://t13.example/")] }]);
        assert_eq!(s.tabs, [tab("Tab 14 é", "https://t14.example/"), tab("Tab 15 é", "https://t15.example/"), tab("Second", "https://second.example/")]);
        assert_eq!(s.splits, [ImportedSplit { a: "https://t14.example/".into(), b: "https://t15.example/".into(), stacked: false }]);

        // Cut anywhere, it reads up to there and never panics.
        for end in 0..log.0.len() {
            let _ = parse_chromium_session(&log.0[..end]);
        }
        assert!(parse_chromium_session(&Log::new(5).0).is_err(), "an encrypted session is said, not passed over");
        assert!(parse_chromium_session(b"nothing like it").is_err());
    }

    #[test]
    fn chromium_profiles_come_in_an_order_that_stays_and_never_as_a_path() {
        let src = r#"{"profile":{"last_used":"Profile 2","info_cache":{
            "Profile 10":{"name":"Ten"},"Default":{"name":"Me"},"Profile 2":{"name":"Work","profile_color_seed":-5715974},"../x":{"name":"Out"},"x/../../y":{"name":"Out"},"..":{}}}}"#;
        let got = parse_chromium_profiles(src).unwrap();
        assert_eq!(got.iter().map(|p| (p.dir.as_str(), p.name.as_str())).collect::<Vec<_>>(), [("Default", "Me"), ("Profile 2", "Work"), ("Profile 10", "Ten")]);
        assert_eq!((got[1].colour.clone(), got[0].colour.clone()), (Some(SpaceColor::Own("#a8c7fa".into())), None));
    }

    /// An LZ4 block of literals only.
    fn packed(json: &str) -> Vec<u8> {
        let mut b = [b"mozLz40\0".as_slice(), &(json.len() as u32).to_le_bytes(), &[0xf0]].concat();
        let mut left = json.len() - 15;
        while left >= 255 {
            b.push(255);
            left -= 255;
        }
        b.push(left as u8);
        b.extend(json.bytes());
        b
    }

    #[test]
    fn mozlz4_unpacks_matches_that_overlap_and_refuses_what_is_broken() {
        // "abc", then 9 bytes from 3 back, then "xyzzy".
        let block = [0x35, b'a', b'b', b'c', 3, 0, 0x50, b'x', b'y', b'z', b'z', b'y'];
        let file = |size: u32, block: &[u8]| [b"mozLz40\0".as_slice(), &size.to_le_bytes(), block].concat();
        assert_eq!(unpack_mozlz4(&file(17, &block)).unwrap(), b"abcabcabcabcxyzzy");
        assert!(unpack_mozlz4(&file(16, &block)).is_err() && unpack_mozlz4(&file(9, &block)).is_err(), "never more than it says");
        assert!(unpack_mozlz4(&file(12, &[0x35, b'a', b'b', b'c', 9, 0, 0x00])).is_err(), "nor from before the start");
        assert!(unpack_mozlz4(&file(u32::MAX, &block)).is_err() && unpack_mozlz4(b"{}").is_err());
        for end in 0..file(17, &block).len() {
            assert!(unpack_mozlz4(&file(17, &block)[..end]).is_err());
        }
        assert_eq!(unpack_mozlz4(&packed(&"long ".repeat(100))).unwrap(), "long ".repeat(100).as_bytes());
    }

    #[test]
    fn firefox_containers_become_spaces_and_its_groups_folders() {
        let containers = parse_firefox_containers(
            r#"{"identities":[
                {"userContextId":1,"public":true,"l10nId":"user-context-work","color":"orange"},
                {"userContextId":6,"public":true,"name":"Client","color":"purple"},
                {"userContextId":5,"public":false,"name":"userContextIdInternal.thumbnail"}]}"#,
        )
        .unwrap();
        let session = r#"{"windows":[{"groups":[{"id":"g","name":"Trip","color":"green"}],"tabs":[
                {"entries":[{"url":"https://pin.example/","title":"Pin"}],"index":1,"pinned":true},
                {"entries":[{"url":"https://a.example/"},{"url":"https://b.example/","title":"B"},{"url":"https://c.example/"}],"index":2},
                {"entries":[{"url":"https://train.example/","title":"Train"}],"index":1,"groupId":"g"},
                {"entries":[{"url":"https://client.example/","title":"Client"}],"index":9,"userContextId":6},
                {"entries":[{"url":"https://unknown.example/","title":"Unknown"}],"index":0,"userContextId":44},
                {"entries":[{"url":"about:config"}],"index":1},{"entries":[]}]},
            {"isPrivate":true,"tabs":[{"entries":[{"url":"https://secret.example/"}],"index":1}]}]}"#;
        let (home, spaces) = parse_firefox_session(&unpack_mozlz4(&packed(session)).unwrap(), &containers).unwrap();
        assert_eq!(home.pins[0].url, "https://pin.example/");
        assert_eq!(home.tabs, [tab("B", "https://b.example/"), tab("Unknown", "https://unknown.example/")]);
        assert_eq!(home.groups, [ImportedGroup { name: "Trip".into(), colour: palette("Green"), tabs: vec![tab("Train", "https://train.example/")] }]);
        assert_eq!(spaces.len(), 1, "only a container with a tab open");
        assert_eq!((spaces[0].name.as_str(), spaces[0].colour.clone(), spaces[0].tabs[0].url.as_str()), ("Client", palette("Lilac"), "https://client.example/"));
        assert_eq!(containers[&1].0, "Work");
    }
}
