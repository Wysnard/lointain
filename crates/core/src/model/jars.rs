//! Cookie jars: each normal space keeps its own logins, cookies and site storage.
//!
//! A jar is one Chromium profile. [`JarId::ORIGINAL`] is the profile Lointain always had
//! (`Profile/Default`): the first space of a first run and of an upgraded session gets it, so
//! nobody is signed out by the upgrade. Every other jar is a folder of its own (`Profile/Jar-N`),
//! made the first time a page of its space opens.
//!
//! Jars belong to spaces, not to tabs: a tab moved to a space with another jar reopens its page
//! there. A space keeps its jar while archived. Deleting a space lets its jar go, and its folder
//! is removed at the next start (Chromium holds it open until then). A jar number is never given
//! out twice, so a new space never finds an old space's cookies.

use super::{Browser, Refused, SpaceId, TabId};

/// A space's cookie jar. `0` is the original profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JarId(pub u64);

impl JarId {
    /// The profile every page used before spaces had jars of their own.
    pub const ORIGINAL: JarId = JarId(0);
}

/// Which jar each space (by name) and archive (by id) has, as `Profile/jars.json` keeps it:
/// rewritten with every save of the session (so a lost session or an older build's save finds
/// each space's jar by its current name, [`Browser::adopt_jar_map`]) and at every start.
///
/// It is also the only thing that ever lets a jar folder be deleted: `dropped` lists the jars
/// let go on purpose (a deleted space or archive, a space reset onto a new jar, a kept jar
/// forgotten), written before Chromium is told to drop them, and only those folders are removed
/// at the next start. A jar no space names for any other reason (a start that did not restore the
/// whole session) is `kept`, under the name of the space it was last seen with, until the person
/// forgets it: it is never given to another space by itself ([`Browser::settle_jars`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct JarMap {
    pub spaces: Vec<(String, u64)>,
    pub archived: Vec<(u64, u64)>,
    /// Jars let go on purpose: their folders go at the next start (0: the original profile's
    /// site logins go, its folder stays).
    pub dropped: Vec<u64>,
    /// Jars on disk that no space names now, by the name of the space they were last seen with
    /// (empty for an archive's). Never deleted unless forgotten: `lointain spaces jars` lists
    /// them, Settings → Spaces and logins and the bar forget them.
    pub kept: Vec<(String, u64)>,
    /// The original profile's space was reset: its saved passwords and autofill go at the next
    /// start. Written before the reset acts, cleared right after the wipe and before Chromium
    /// starts, so a crash on either side never wipes twice nor skips it.
    pub wipe_original: bool,
    /// The original profile was let go (its space or archive deleted): it is never given to a
    /// space again. Its site logins go once (`dropped` holds 0 until then); what Web Store
    /// extensions keep there stays.
    pub original_gone: bool,
}

impl JarMap {
    /// Records that `jar` was let go on purpose (see [`JarMap::dropped`]).
    pub fn drop_jar(&mut self, jar: u64) {
        if !self.dropped.contains(&jar) {
            self.dropped.push(jar);
        }
        if jar == 0 {
            self.original_gone = true;
        }
        self.kept.retain(|(_, j)| *j != jar);
    }

    /// The map with `b`'s spaces and archives as they are now (a rename, a new space), keeping
    /// what only this map knows (drops, kept jars, a pending wipe).
    pub fn with_spaces_of(&self, b: &Browser) -> JarMap {
        let now = b.jar_map();
        let used: std::collections::BTreeSet<u64> = b.jars_in_use().into_iter().map(|j| j.0).collect();
        JarMap { spaces: now.spaces, archived: now.archived, kept: self.kept.iter().filter(|(_, j)| !used.contains(j)).cloned().collect(), ..self.clone() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JarPlan {
    pub keep: Vec<JarId>,
    pub seed: Vec<JarId>,
    /// Empty the original profile's site data, passwords and autofill (its space was reset).
    pub wipe_original: bool,
}

impl Browser {
    pub(crate) fn fresh_jar(&mut self) -> JarId {
        let j = JarId(self.next_jar);
        self.next_jar += 1;
        j
    }

    /// The jar the next new space gets (the session saves it, so numbers are never reused).
    pub fn next_jar(&self) -> u64 {
        self.next_jar
    }

    /// The jar of `space`'s pages. `None` for the private space (its pages live in the private
    /// session's in-memory jar) and for a space that does not exist.
    pub fn space_jar(&self, space: SpaceId) -> Option<JarId> {
        self.space(space).filter(|s| !s.private).map(|s| s.jar)
    }

    /// The jar `tab`'s page lives in (see [`Browser::space_jar`]).
    pub fn tab_jar(&self, tab: TabId) -> Option<JarId> {
        self.tab(tab).and_then(|t| self.space_jar(t.space))
    }

    /// Gives `space` a new, empty jar: every login, cookie and bit of site storage it had is
    /// left behind (the app closes its pages first and tells Chromium to drop the old jar).
    /// Returns the old jar and the new one. Refused for the private space.
    ///
    /// The space on the original profile keeps it (Settings → Extensions and the Web Store's
    /// extensions live there): the old and new jar are the same, and the profile's site data,
    /// saved passwords and autofill are emptied at the next start ([`Browser::wipe_original`]).
    pub fn renew_jar(&mut self, space: SpaceId) -> Result<(JarId, JarId), Refused> {
        let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
        if s.private {
            return Err(Refused::AcrossPrivate);
        }
        let old = s.jar;
        if old == JarId::ORIGINAL {
            self.wipe_original = true;
            return Ok((old, old));
        }
        let new = self.fresh_jar();
        self.spaces.iter_mut().find(|s| s.id == space).expect("checked").jar = new;
        Ok((old, new))
    }

    /// After an undo puts an older copy of the browser back (`self`), keeps what jars never take
    /// back from `newer`: the counter (a number given out is never given again) and each
    /// space's current jar (logins cleared stay cleared).
    pub fn carry_jars_from(&mut self, newer: &Browser) {
        self.next_jar = self.next_jar.max(newer.next_jar);
        for s in self.spaces.iter_mut().filter(|s| !s.private) {
            if let Some(n) = newer.space(s.id) {
                s.jar = n.jar;
            }
        }
        // Never two spaces on one jar: a repeat (which only a snapshot from before a restart
        // could make) gets a fresh, empty jar rather than another space's logins.
        let mut seen = std::collections::BTreeSet::new();
        for a in &self.archived {
            seen.insert(a.jar);
        }
        for i in 0..self.spaces.len() {
            if !self.spaces[i].private && !seen.insert(self.spaces[i].jar) {
                let j = self.fresh_jar();
                self.spaces[i].jar = j;
                seen.insert(j);
            }
        }
    }

    /// Jar folders on disk the session may not know (a lost or unreadable session, an older
    /// build's save): no new space is ever given one of them.
    pub fn reserve_jars(&mut self, on_disk: &[u64]) {
        if let Some(m) = on_disk.iter().max() {
            self.next_jar = self.next_jar.max(m + 1);
        }
    }

    /// Which jar each space and archive has, for `Profile/jars.json`: written before every start,
    /// so a start whose session cannot say which jar folder is whose can find out.
    pub fn jar_map(&self) -> JarMap {
        JarMap {
            spaces: self.spaces.iter().filter(|s| !s.private).map(|s| (s.name.clone(), s.jar.0)).collect(),
            archived: self.archived.iter().map(|a| (a.id.0, a.jar.0)).collect(),
            ..JarMap::default()
        }
    }

    /// At start, before Chromium: puts jars that no space names back where they belong, and
    /// returns the map to write. `prev` is the map the last start wrote (with the drops recorded
    /// since), `on_disk` the jar folders there are (the original profile always is).
    ///
    /// - The original profile is never left to nobody while it may be someone's: when no space or
    ///   archive has it and it was never let go (`original_gone`), the first space takes it back,
    ///   if that space's own jar holds nothing yet (a start that did not restore).
    /// - Every other jar folder no space names is kept, under its last name, until forgotten:
    ///   nothing is deleted for not being named (only `dropped` jars go), and a kept jar is never
    ///   given to a space by itself, not even one of the same name made later.
    pub fn settle_jars(&mut self, prev: &JarMap, on_disk: &[u64]) -> JarMap {
        self.reserve_jars(on_disk);
        self.reserve_jars(&prev.dropped);
        let present = |j: u64| j == 0 || on_disk.contains(&j);
        let dropped: Vec<u64> = prev.dropped.clone();
        // Where each jar was last seen, newest first: the last start's spaces, then what it kept.
        let mut seen: Vec<(String, u64)> = prev.spaces.clone();
        seen.extend(prev.kept.iter().cloned());
        seen.extend(prev.archived.iter().map(|(_, j)| (String::new(), *j)));
        let in_use = |b: &Browser| -> std::collections::BTreeSet<u64> { b.jars_in_use().into_iter().map(|j| j.0).collect() };
        let normal: Vec<usize> = (0..self.spaces.len()).filter(|&i| !self.spaces[i].private).collect();
        let gone = prev.original_gone || dropped.contains(&0);
        if let Some(&first) = normal.first()
            && !in_use(self).contains(&0)
            && !gone
            && !present(self.spaces[first].jar.0)
        {
            let replaced = self.spaces[first].jar;
            self.spaces[first].jar = JarId::ORIGINAL;
            self.jar_seeds.retain(|j| *j != replaced);
        }
        // Any space or archived space that still names a dropped jar (or the let-go original
        // profile) from a session saved before a crash starts empty instead of reading what is
        // left there.
        let is_dropped = |j: JarId| (gone && j == JarId::ORIGINAL) || dropped.contains(&j.0);
        for &i in &normal {
            if is_dropped(self.spaces[i].jar) {
                let replaced = self.spaces[i].jar;
                let j = self.fresh_jar();
                self.spaces[i].jar = j;
                self.jar_seeds.retain(|s| *s != replaced);
            }
        }
        for i in 0..self.archived.len() {
            if is_dropped(self.archived[i].jar) {
                let replaced = self.archived[i].jar;
                let j = self.fresh_jar();
                self.archived[i].jar = j;
                self.jar_seeds.retain(|s| *s != replaced);
            }
        }
        let used = in_use(self);
        let mut map = self.jar_map();
        map.dropped = dropped.clone();
        map.original_gone = gone;
        map.wipe_original = prev.wipe_original;
        for (n, j) in seen {
            if present(j) && !(j == 0 && gone) && !used.contains(&j) && !dropped.contains(&j) && !map.kept.iter().any(|(_, k)| *k == j) {
                map.kept.push((n, j));
            }
        }
        // A kept jar the last map did not know (a folder from a session that is gone): kept,
        // nameless.
        for &j in on_disk {
            if !used.contains(&j) && !dropped.contains(&j) && !map.kept.iter().any(|(_, k)| *k == j) {
                map.kept.push((String::new(), j));
            }
        }
        map.kept.sort_by_key(|(_, j)| *j);
        map
    }

    /// The session cannot say which jar folder is whose, though folders are on disk: it has no
    /// jars (this build's first start after the upgrade quit or crashed before it saved, or an
    /// older build saved over it), or it was lost and a first run stands in for it. Each space
    /// takes the jar `map` names for it (by name; an archive by id) when that folder is on disk
    /// and no other space took it; any other space but the one on the original profile gets a
    /// fresh, empty jar. Nothing is copied. Returns the spaces and archives that start empty.
    pub fn adopt_jar_map(&mut self, map: &JarMap, on_disk: &[u64]) -> Vec<String> {
        self.reserve_jars(on_disk);
        self.reserve_jars(&map.dropped);
        self.jar_seeds.clear();
        let mut used: std::collections::BTreeSet<JarId> = self.spaces.iter().filter(|s| !s.private && s.jar == JarId::ORIGINAL).map(|s| s.jar).collect();
        let mut empty = vec![];
        for i in 0..self.spaces.len() {
            if self.spaces[i].private || self.spaces[i].jar == JarId::ORIGINAL {
                continue;
            }
            let name = self.spaces[i].name.trim().to_lowercase();
            let found = map.spaces.iter().find(|(n, j)| n.trim().to_lowercase() == name && *j != 0 && on_disk.contains(j) && !map.dropped.contains(j) && !used.contains(&JarId(*j)));
            self.spaces[i].jar = match found {
                Some((_, j)) => JarId(*j),
                None => {
                    empty.push(self.spaces[i].name.clone());
                    self.fresh_jar()
                }
            };
            used.insert(self.spaces[i].jar);
        }
        for i in 0..self.archived.len() {
            let id = self.archived[i].id.0;
            let found = map.archived.iter().find(|(a, j)| *a == id && *j != 0 && on_disk.contains(j) && !map.dropped.contains(j) && !used.contains(&JarId(*j)));
            self.archived[i].jar = match found {
                Some((_, j)) => JarId(*j),
                None => {
                    empty.push(self.archived[i].name.clone());
                    self.fresh_jar()
                }
            };
            used.insert(self.archived[i].jar);
        }
        empty
    }

    /// Every jar a space or an archived space still names.
    pub fn jars_in_use(&self) -> Vec<JarId> {
        let mut v: Vec<JarId> = self.spaces.iter().filter(|s| !s.private).map(|s| s.jar).chain(self.archived.iter().map(|a| a.jar)).collect();
        v.sort();
        v.dedup();
        v
    }

    /// What Chromium needs to know about jars before it starts (see [`JarPlan`]).
    pub fn jar_plan(&self) -> JarPlan {
        JarPlan { keep: self.jars_in_use(), seed: self.jar_seeds.clone(), wipe_original: self.wipe_original }
    }

    /// Puts a save's jars back: `spaces` for the normal spaces in order, `archived` for the
    /// archived ones, `next` the saved counter (0 in a save from before jars).
    ///
    /// A save from before jars (every one `None`, `next` 0) is an upgrade: the first space keeps
    /// the original profile and the others get jars numbered in order, each listed in
    /// [`Browser::jar_seeds`] to start as a copy of the original profile. When jar folders are
    /// already on disk (a start before this one quit before it saved), the app does not seed:
    /// it calls [`Browser::adopt_jar_map`] instead. A jar missing or named twice in a newer save
    /// gets a fresh, empty jar.
    pub(crate) fn restore_jars(&mut self, spaces: &[Option<u64>], archived: &[Option<u64>], next: u64) {
        let upgrade = next == 0 && spaces.iter().chain(archived).all(Option::is_none);
        let mut taken = std::collections::BTreeSet::new();
        let mut want: Vec<Option<JarId>> = spaces.iter().chain(archived).map(|j| j.map(JarId).filter(|j| taken.insert(*j))).collect();
        let normal = self.spaces.iter().filter(|s| !s.private).count();
        want.resize(normal + self.archived.len(), None);
        self.next_jar = taken.iter().map(|j| j.0 + 1).max().unwrap_or(0).max(next).max(1);
        self.jar_seeds.clear();
        if upgrade && !want.is_empty() {
            want[0] = Some(JarId::ORIGINAL);
            taken.insert(JarId::ORIGINAL);
        }
        let mut jars = Vec::with_capacity(want.len());
        for w in want {
            let j = match w {
                Some(j) => j,
                None => {
                    let j = self.fresh_jar();
                    if upgrade {
                        self.jar_seeds.push(j);
                    }
                    j
                }
            };
            jars.push(j);
        }
        let mut it = jars.into_iter();
        for s in self.spaces.iter_mut().filter(|s| !s.private) {
            s.jar = it.next().expect("one per space");
        }
        for a in &mut self.archived {
            a.jar = it.next().expect("one per archive");
        }
    }

    /// The jar invariants, as a list of what is wrong: no two spaces (live or archived) share a
    /// jar, and the counter is past every jar given out.
    pub(crate) fn check_jars(&self) -> Vec<String> {
        let mut bad = vec![];
        let mut seen = std::collections::BTreeSet::new();
        for j in self.spaces.iter().filter(|s| !s.private).map(|s| s.jar).chain(self.archived.iter().map(|a| a.jar)) {
            if !seen.insert(j) {
                bad.push(format!("jar {} used by two spaces", j.0));
            }
            if j.0 >= self.next_jar {
                bad.push(format!("jar {} not below the next jar {}", j.0, self.next_jar));
            }
        }
        bad
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> (Browser, SpaceId, SpaceId) {
        let b = Browser::first_run(&["Personal".into(), "Work".into()]);
        let (p, w) = (b.spaces[0].id, b.spaces[1].id);
        (b, p, w)
    }

    #[test]
    fn a_first_run_gives_the_first_space_the_original_profile_and_each_other_its_own() {
        let (mut b, p, w) = two();
        assert_eq!(b.space_jar(p), Some(JarId::ORIGINAL));
        assert_eq!(b.space_jar(w), Some(JarId(1)));
        let x = b.new_space("Side");
        assert_eq!(b.space_jar(x), Some(JarId(2)));
        assert!(b.check().is_empty(), "{:?}", b.check());
    }

    #[test]
    fn a_tab_uses_its_space_jar_and_a_private_tab_none() {
        let (mut b, _, w) = two();
        let t = b.new_tab(w, "https://a.example").unwrap();
        assert_eq!(b.tab_jar(t), Some(JarId(1)));
        let (ps, _) = b.open_private("Private");
        let pt = b.new_tab(ps, "https://b.example").unwrap();
        assert_eq!(b.tab_jar(pt), None, "private pages never use a space jar");
        assert_eq!(b.renew_jar(ps), Err(Refused::AcrossPrivate));
    }

    #[test]
    fn a_deleted_space_jar_is_never_given_out_again() {
        let (mut b, _, w) = two();
        b.close_space(w).unwrap();
        assert_eq!(b.jars_in_use(), vec![JarId::ORIGINAL]);
        let n = b.new_space("New");
        assert_eq!(b.space_jar(n), Some(JarId(2)), "jar 1 was Work's: a new space never reads it");
    }

    #[test]
    fn archiving_keeps_the_jar_and_restoring_gives_it_back() {
        let (mut b, _, w) = two();
        let (aid, _, _) = b.archive_space(w, 1).unwrap();
        assert_eq!(b.jars_in_use(), vec![JarId::ORIGINAL, JarId(1)], "an archived space keeps its jar");
        let back = b.restore_archived_space(aid).unwrap();
        assert_eq!(b.space_jar(back), Some(JarId(1)));
        assert!(b.check().is_empty(), "{:?}", b.check());
    }

    #[test]
    fn renewing_a_jar_gives_a_fresh_one_and_leaves_the_others() {
        let (mut b, p, w) = two();
        assert_eq!(b.renew_jar(w), Ok((JarId(1), JarId(2))));
        assert_eq!(b.space_jar(p), Some(JarId::ORIGINAL));
        assert!(!b.wipe_original);
        // The original profile stays its space's (extensions live there): emptied at next start.
        assert_eq!(b.renew_jar(p), Ok((JarId::ORIGINAL, JarId::ORIGINAL)));
        assert!(b.wipe_original && b.jar_plan().wipe_original);
        assert!(b.check().is_empty(), "{:?}", b.check());
    }

    #[test]
    fn an_undone_snapshot_never_takes_a_jar_number_or_a_cleared_jar_back() {
        let (b, _, w) = two();
        let mut older = b.clone();
        let mut b = b;
        b.renew_jar(w).unwrap(); // Work: jar 2
        b.new_space("Later"); // jar 3
        older.carry_jars_from(&b);
        assert_eq!(older.space_jar(w), Some(JarId(2)));
        assert_eq!(older.new_space("Next").0, older.spaces.last().unwrap().id.0);
        assert_eq!(older.spaces.last().unwrap().jar, JarId(4), "jar 3 was given out already");
        assert!(older.check().is_empty(), "{:?}", older.check());
    }

    #[test]
    fn a_lost_session_never_hands_out_a_jar_folder_still_on_disk() {
        let (mut b, _, _) = two();
        b.reserve_jars(&[2, 3]);
        let n = b.new_space("Kids");
        assert_eq!(b.space_jar(n), Some(JarId(4)), "Jar-2 and Jar-3 hold other spaces' logins");
    }

    #[test]
    fn a_session_without_jars_over_jar_folders_takes_them_back_from_the_map() {
        // Start 1 of the upgrade: Personal 0, Work 1, Bank 2 seeded; the map is written.
        let mut b = Browser::first_run(&["Personal".into(), "Work".into(), "Bank".into()]);
        b.restore_jars(&[None, None, None], &[], 0);
        assert_eq!(b.jar_seeds, vec![JarId(1), JarId(2)]);
        let map = b.jar_map();
        // It quit before saving: start 2 reads the same session, and the folders are there.
        let mut again = Browser::first_run(&["Personal".into(), "Work".into(), "Bank".into()]);
        again.restore_jars(&[None, None, None], &[], 0);
        let empty = again.adopt_jar_map(&map, &[1, 2]);
        assert!(empty.is_empty(), "every space found its folder: {empty:?}");
        assert!(again.jar_seeds.is_empty(), "nothing is copied twice");
        assert_eq!(again.spaces.iter().map(|s| s.jar.0).collect::<Vec<_>>(), vec![0, 1, 2]);
        // A lost session: a first run whose Work was renamed Bank finds Bank's folder, never Work's.
        let mut lost = Browser::first_run(&["Personal".into(), "Work".into()]);
        let empty = lost.adopt_jar_map(&JarMap { spaces: vec![("Personal".into(), 0), ("Bank".into(), 1)], ..JarMap::default() }, &[1]);
        assert_eq!(empty, vec!["Work".to_string()]);
        assert_eq!(lost.spaces[1].jar, JarId(2), "Work starts empty, never in Bank's jar 1");
        assert!(lost.check().is_empty(), "{:?}", lost.check());
        // A mapped jar whose folder is gone is not taken back: a fresh number above the folders.
        let mut gone = Browser::first_run(&["Personal".into(), "Work".into()]);
        let empty = gone.adopt_jar_map(&JarMap { spaces: vec![("Work".into(), 5)], ..JarMap::default() }, &[7]);
        assert_eq!((empty, gone.spaces[1].jar), (vec!["Work".to_string()], JarId(8)));
    }

    #[test]
    fn an_upgrade_keeps_the_original_profile_first_and_seeds_the_rest_the_same_way_every_time() {
        for _ in 0..2 {
            let (mut b, p, w) = two();
            b.restore_jars(&[None, None], &[], 0);
            assert_eq!((b.space_jar(p), b.space_jar(w)), (Some(JarId::ORIGINAL), Some(JarId(1))));
            assert_eq!(b.jar_plan(), JarPlan { keep: vec![JarId(0), JarId(1)], seed: vec![JarId(1)], wipe_original: false });
        }
    }

    #[test]
    fn a_saved_session_keeps_its_jars_and_mends_a_repeated_one_without_seeding() {
        let (mut b, p, w) = two();
        b.restore_jars(&[Some(4), Some(4)], &[], 7);
        assert_eq!(b.space_jar(p), Some(JarId(4)));
        assert_eq!(b.space_jar(w), Some(JarId(7)), "the repeat gets a fresh, empty jar");
        assert!(b.jar_seeds.is_empty(), "a newer save never copies the original profile");
        assert!(b.check().is_empty(), "{:?}", b.check());
        // A damaged save whose counter is behind one of its jars: the counter moves past it.
        let (mut c, p, w) = two();
        c.restore_jars(&[Some(9), None], &[], 3);
        assert_eq!((c.space_jar(p), c.space_jar(w)), (Some(JarId(9)), Some(JarId(10))));
        assert!(c.check().is_empty(), "{:?}", c.check());
    }

    /// Finding 1 (review of e42fc20): a start that gave the first space a new jar left jar 0 named
    /// by nobody and its logins were deleted, and so was the jar of a space the person had made.
    /// Now nothing is deleted for not being named: the first space takes the original profile
    /// back, the made space's jar is kept under its name, and nothing is dropped.
    #[test]
    fn a_first_space_on_a_new_jar_takes_the_original_profile_back_and_nothing_is_deleted() {
        let mut b = Browser::first_run(&["Personal".into(), "Work".into()]);
        b.new_space("Side");
        let prev = b.jar_map();
        // A start with other spaces than the last one saved: Home is new, and Side is not there.
        let mut fresh = Browser::first_run(&["Home".into(), "Work".into()]);
        fresh.restore_jars(&[None, Some(1)], &[], 3);
        let map = fresh.settle_jars(&prev, &[1, 2]);
        assert_eq!(fresh.spaces[0].jar, JarId::ORIGINAL, "Home takes the original profile back");
        assert_eq!(fresh.spaces[1].jar, JarId(1), "Work keeps its jar by name");
        assert!(map.dropped.is_empty(), "nothing is deleted at this start");
        assert_eq!(map.kept, vec![("Side".to_string(), 2)], "Side's jar is kept, under its name");
        assert!(fresh.check().is_empty(), "{:?}", fresh.check());
        // A Side made again later does not take those logins by itself (review of 9fc7708,
        // finding 6): a new space is not the old one. The jar stays kept until the person
        // forgets it.
        let mut again = Browser::first_run(&["Home".into(), "Work".into(), "Side".into()]);
        again.restore_jars(&[Some(0), Some(1), None], &[], fresh.next_jar());
        let map2 = again.settle_jars(&map, &[1, 2]);
        assert_ne!(again.spaces[2].jar, JarId(2), "a new Side starts empty");
        assert_eq!(map2.kept, vec![("Side".to_string(), 2)], "the old one stays kept");
    }

    /// What `settle_jars` never does: take a jar from a space with logins of its own, take the
    /// original profile while a space has it or after it was let go, or take back a jar that was
    /// let go.
    #[test]
    fn settling_jars_never_takes_logins_from_anyone() {
        let names = |v: &[&str]| v.iter().map(|n| n.to_string()).collect::<Vec<String>>();
        // The first space has logins of its own (Jar-3 on disk): it keeps them; jar 0 is kept.
        let mut b = Browser::first_run(&names(&["Home", "Work"]));
        b.spaces[0].jar = JarId(3);
        b.next_jar = 4;
        let map = b.settle_jars(&JarMap { spaces: vec![("Personal".into(), 0)], ..JarMap::default() }, &[1, 3]);
        assert_eq!(b.spaces[0].jar, JarId(3), "its own logins stay");
        assert!(map.kept.contains(&("Personal".to_string(), 0)), "the original profile is kept: {map:?}");
        // Another space has the original profile: the first (empty) space does not take it.
        let mut c = Browser::first_run(&names(&["Home", "Work"]));
        c.spaces[0].jar = JarId(5);
        c.spaces[1].jar = JarId::ORIGINAL;
        c.next_jar = 6;
        c.settle_jars(&JarMap::default(), &[]);
        assert_eq!((c.spaces[0].jar, c.spaces[1].jar), (JarId(5), JarId::ORIGINAL));
        // The original profile was let go (its space deleted): nobody takes it back.
        let mut d = Browser::first_run(&names(&["Home", "Work"]));
        d.spaces[0].jar = JarId(5);
        d.next_jar = 6;
        d.settle_jars(&JarMap { dropped: vec![0], ..JarMap::default() }, &[1]);
        assert_eq!(d.spaces[0].jar, JarId(5), "a let-go profile stays let go");
        // A space with logins of its own keeps them over a kept jar of its name.
        let mut e = Browser::first_run(&names(&["Personal", "Work"]));
        let map = e.settle_jars(&JarMap { kept: vec![("Work".into(), 7)], ..JarMap::default() }, &[1, 7]);
        assert_eq!(e.spaces[1].jar, JarId(1), "Work's own Jar-1 stays");
        assert!(map.kept.contains(&("Work".to_string(), 7)));
        // A jar that was let go is never taken back by name.
        let mut f = Browser::first_run(&names(&["Personal", "Work"]));
        let map = f.settle_jars(&JarMap { spaces: vec![("Work".into(), 7)], dropped: vec![7], ..JarMap::default() }, &[7]);
        assert_eq!(f.spaces[1].jar, JarId(1), "Work starts empty rather than in a let-go jar");
        assert_eq!((map.dropped, map.kept), (vec![7], vec![]));
    }

    /// Finding 2: a start that does not restore the whole session (an unreadable session, a
    /// fresh start) saves a session that names only the configured spaces. The next start must
    /// not delete the jars of the spaces it no longer names.
    #[test]
    fn a_start_that_did_not_restore_deletes_no_jar() {
        let mut b = Browser::first_run(&["Personal".into(), "Work".into()]);
        b.new_space("Bank");
        let prev = b.jar_map();
        // A fresh start: a first run stands in for the session, and is saved as it is.
        // As main.rs does: the session cannot say which folder is whose, so the map does.
        let mut first = Browser::first_run(&["Personal".into(), "Work".into()]);
        first.adopt_jar_map(&prev, &[1, 2]);
        let map = first.settle_jars(&prev, &[1, 2]);
        assert_eq!(first.spaces.iter().map(|s| s.jar.0).collect::<Vec<_>>(), vec![0, 1], "both take their jars back from the map");
        assert!(map.dropped.is_empty());
        assert_eq!(map.kept, vec![("Bank".to_string(), 2)], "Bank's jar is kept");
        // The next start, from that session: Bank's jar is still not deleted.
        let saved = crate::session::save(&first);
        let mut next = crate::session::restore(&saved).unwrap();
        let map2 = next.settle_jars(&map, &[1, 2]);
        assert!(map2.dropped.is_empty() && map2.kept == vec![("Bank".to_string(), 2)]);
    }

    /// Review of 9fc7708, finding 1: jars.json written only at start went stale within a
    /// session. Work renamed Bank, a new Work made (jar 2), then the session lost: the stale map
    /// gave the new Work jar 1, Bank's logins. The map now follows every save of the session.
    #[test]
    fn a_lost_session_never_gives_a_renamed_spaces_logins_to_a_new_space_of_its_old_name() {
        let mut b = Browser::first_run(&["Personal".into(), "Work".into()]);
        let at_start = b.settle_jars(&JarMap::default(), &[]);
        let work = b.spaces[1].id;
        b.rename_space(work, "Bank").unwrap();
        let new_work = b.new_space("Work");
        assert_eq!(b.space_jar(new_work), Some(JarId(2)));
        // What a save of the session writes now.
        let saved_map = at_start.with_spaces_of(&b);
        assert_eq!(saved_map.spaces, vec![("Personal".to_string(), 0), ("Bank".to_string(), 1), ("Work".to_string(), 2)]);
        // The session is lost: a first run (Personal, Work) takes jars back from the map.
        let mut lost = Browser::first_run(&["Personal".into(), "Work".into()]);
        lost.adopt_jar_map(&saved_map, &[1, 2]);
        assert_eq!(lost.spaces[1].jar, JarId(2), "the new Work gets its own jar, never Bank's");
        let map = lost.settle_jars(&saved_map, &[1, 2]);
        assert_eq!(map.kept, vec![("Bank".to_string(), 1)], "Bank's logins are kept, not handed out");
    }

    /// Review of 9fc7708, finding 2: once the original profile is let go (its space deleted), no
    /// space is ever given it again, at any later start: the reviewer's sequence, delete
    /// Personal, make Kids, move it first, restart twice.
    #[test]
    fn a_deleted_original_profile_is_never_given_to_a_later_first_space() {
        let mut b = Browser::first_run(&["Personal".into(), "Work".into()]);
        let mut map = b.settle_jars(&JarMap::default(), &[]);
        let personal = b.spaces[0].id;
        b.close_space(personal).unwrap();
        map.drop_jar(0);
        let kids = b.new_space("Kids");
        b.reorder_space(kids, 0).unwrap();
        assert_eq!(b.spaces[0].id, kids);
        for start in 0..2 {
            let saved = crate::session::save(&b);
            let mut next = crate::session::restore(&saved).unwrap();
            map = next.settle_jars(&map.with_spaces_of(&next), &[1]);
            // What main.rs does once the wipe is done: 0 leaves `dropped`, `original_gone` stays.
            map.dropped.retain(|j| *j != 0);
            assert!(map.original_gone, "start {start}");
            assert!(next.spaces.iter().all(|s| s.jar != JarId::ORIGINAL), "start {start}: nobody gets the original profile");
            assert!(!map.kept.iter().any(|(_, j)| *j == 0), "start {start}: nor is it offered as kept");
            b = next;
        }
    }

    /// Finding 2, its other half: a session saved before the crash still gives a space the
    /// let-go original profile; that space starts empty instead of reading what is left there,
    /// and dropping jar 0 marks it gone at once, in the map itself.
    #[test]
    fn a_space_still_naming_the_let_go_original_profile_starts_empty() {
        let mut map = JarMap::default();
        map.drop_jar(0);
        assert!(map.original_gone, "gone for good from the moment it is dropped");
        let mut b = Browser::first_run(&["Personal".into(), "Work".into()]);
        let after = b.settle_jars(&JarMap { original_gone: true, ..JarMap::default() }, &[1]);
        assert_ne!(b.spaces[0].jar, JarId::ORIGINAL, "Personal starts in a new, empty jar");
        assert!(after.original_gone);
        assert!(b.check().is_empty(), "{:?}", b.check());
    }

    /// Finding 4: a drop is recorded in the map before Chromium is told, so a start that follows
    /// a crash (the session not saved since) still deletes the jar, even when the session it
    /// restores names it (a reset onto a new jar), rather than bringing back a half-wiped jar.
    #[test]
    fn a_recorded_drop_wins_over_a_session_that_still_names_the_jar() {
        let (mut b, _, w) = two();
        let saved = crate::session::save(&b);
        let mut map = b.jar_map();
        b.renew_jar(w).unwrap();
        map.drop_jar(1);
        // Crash: the session on disk still gives Work jar 1, and another space's Jar-2 is on disk.
        let mut back = crate::session::restore(&saved).unwrap();
        let next = back.settle_jars(&map, &[1, 2]);
        assert_eq!(next.dropped, vec![1], "jar 1 goes at this start, whoever names it");
        assert!(back.jars_in_use().iter().all(|j| !next.dropped.contains(&j.0)), "no space stays on a dropped jar: {:?}", back.jars_in_use());
        assert!(next.spaces.iter().all(|(_, j)| !next.dropped.contains(j) && *j != 2), "replacement never collides with dropped or on-disk jar: {:?}", next.spaces);
        assert!(next.archived.iter().all(|(_, j)| !next.dropped.contains(j) && *j != 2));
        assert_eq!(back.spaces[1].jar, JarId(3), "replacement jar advances past on_disk Jar-2");
        assert_eq!(next.kept, vec![(String::new(), 2)], "unrelated on-disk Jar-2 stays kept");
        assert!(back.check().is_empty(), "{:?}", back.check());

        // Archived space still referencing a dropped non-zero jar is also reassigned past on_disk.
        let (mut b2, _, w2) = two();
        let (aid, _, _) = b2.archive_space(w2, 1).unwrap();
        let saved2 = crate::session::save(&b2);
        let mut map2 = b2.jar_map();
        map2.drop_jar(1);
        let mut back2 = crate::session::restore(&saved2).unwrap();
        let next2 = back2.settle_jars(&map2, &[1, 4]);
        assert!(back2.jars_in_use().iter().all(|j| !next2.dropped.contains(&j.0)));
        assert_eq!(back2.archived.iter().find(|a| a.id == aid).unwrap().jar, JarId(5));
        assert!(next2.archived.iter().all(|(_, j)| !next2.dropped.contains(j) && *j != 4));
        assert!(back2.check().is_empty(), "{:?}", back2.check());
    }

    #[test]
    fn settle_jars_never_hijacks_existing_on_disk_jar_when_reassigning_original() {
        let mut b = Browser::first_run(&["Personal".into(), "Work".into()]);
        // Session counter is 2, while Jar-2 and Jar-3 already exist on disk.
        let after = b.settle_jars(&JarMap { original_gone: true, dropped: vec![0], ..JarMap::default() }, &[1, 2, 3]);
        assert_eq!(b.spaces[0].jar, JarId(4), "must skip on-disk Jar-2 and Jar-3");
        assert!(b.jars_in_use().iter().all(|j| !after.dropped.contains(&j.0)));
        assert!(after.kept.iter().any(|(_, j)| *j == 2) && after.kept.iter().any(|(_, j)| *j == 3));
        assert!(b.check().is_empty(), "{:?}", b.check());
    }

    /// Over random sequences of everything that touches jars (new space, delete, archive,
    /// restore, delete an archive, sign out, a save and restore, an undone snapshot): no two
    /// spaces share a jar, the counter is past every jar, and a jar once let go (its space
    /// deleted, its archive deleted, signed out) is never handed to a space again. Sampled:
    /// 400 sequences of 40 steps.
    #[test]
    fn jars_stay_apart_and_a_let_go_jar_never_comes_back() {
        let mut seed: u64 = 0x5eed_1a25;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as usize) % n.max(1)
        };
        for _ in 0..400 {
            let mut b = Browser::first_run(&["Personal".into(), "Work".into()]);
            let mut gone: std::collections::BTreeSet<JarId> = Default::default();
            let mut snapshot: Option<Browser> = None;
            for _ in 0..40 {
                let before: std::collections::BTreeSet<JarId> = b.jars_in_use().into_iter().collect();
                let normal: Vec<SpaceId> = b.spaces.iter().filter(|s| !s.private).map(|s| s.id).collect();
                let pick = normal[rnd(normal.len())];
                match rnd(9) {
                    0 => {
                        b.new_space("S");
                    }
                    1 => {
                        let _ = b.close_space(pick);
                    }
                    2 => {
                        let _ = b.archive_space(pick, 1);
                    }
                    3 if !b.archived.is_empty() => {
                        let id = b.archived[rnd(b.archived.len())].id;
                        let _ = b.restore_archived_space(id);
                    }
                    4 if !b.archived.is_empty() => {
                        let id = b.archived[rnd(b.archived.len())].id;
                        let _ = b.delete_archived_space(id);
                    }
                    5 => {
                        let _ = b.renew_jar(pick);
                    }
                    6 => {
                        let saved = crate::session::save(&b);
                        let json = serde_json::to_string(&saved).unwrap();
                        b = crate::session::restore(&serde_json::from_str(&json).unwrap()).unwrap();
                        assert!(b.jar_seeds.is_empty(), "a save with jars seeds nothing");
                        // Also exercise settle_jars with a dropped jar and an extra on-disk jar.
                        let extra_disk = b.next_jar() + 1;
                        let mut on_disk: Vec<u64> = b.jars_in_use().into_iter().filter(|j| j.0 != 0).map(|j| j.0).collect();
                        on_disk.push(extra_disk);
                        let mut prev = b.jar_map();
                        for g in &gone {
                            prev.drop_jar(g.0);
                        }
                        let settled = b.settle_jars(&prev, &on_disk);
                        assert!(b.jars_in_use().iter().all(|j| !settled.dropped.contains(&j.0) && j.0 != extra_disk));
                        assert!(settled.spaces.iter().all(|(_, j)| !settled.dropped.contains(j) && *j != extra_disk));
                        assert!(settled.archived.iter().all(|(_, j)| !settled.dropped.contains(j) && *j != extra_disk));
                        // A restart: no undo reaches back past it (space ids are new).
                        snapshot = None;
                    }
                    7 => snapshot = Some(b.clone()),
                    _ => {
                        if let Some(mut older) = snapshot.take() {
                            older.carry_jars_from(&b);
                            // An undo brings back the spaces of the snapshot: their jars were
                            // never handed to another space meanwhile, so they may live again.
                            for j in older.jars_in_use() {
                                gone.remove(&j);
                            }
                            b = older;
                        }
                    }
                }
                assert!(b.check().is_empty(), "{:?}", b.check());
                let after: std::collections::BTreeSet<JarId> = b.jars_in_use().into_iter().collect();
                for j in after.difference(&before) {
                    assert!(!gone.contains(j), "jar {} came back after it was let go", j.0);
                }
                gone.extend(before.difference(&after).copied());
            }
        }
    }
}
