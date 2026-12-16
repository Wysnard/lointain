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

/// What Chromium is told before it starts: the jars the session still names (every other jar
/// folder is a deleted space's and goes), and the jars to start as a copy of the original
/// profile (an upgraded session's spaces, so they stay signed in).
/// Which jar each space (by name) and archive (by id) had, as `Profile/jars.json` keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct JarMap {
    pub spaces: Vec<(String, u64)>,
    pub archived: Vec<(u64, u64)>,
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
        }
    }

    /// The session cannot say which jar folder is whose, though folders are on disk: it has no
    /// jars (this build's first start after the upgrade quit or crashed before it saved, or an
    /// older build saved over it), or it was lost and a first run stands in for it. Each space
    /// takes the jar `map` names for it (by name; an archive by id) when that folder is on disk
    /// and no other space took it; any other space but the one on the original profile gets a
    /// fresh, empty jar. Nothing is copied. Returns the spaces and archives that start empty.
    pub fn adopt_jar_map(&mut self, map: &JarMap, on_disk: &[u64]) -> Vec<String> {
        self.reserve_jars(on_disk);
        self.jar_seeds.clear();
        let mut used: std::collections::BTreeSet<JarId> = self.spaces.iter().filter(|s| !s.private && s.jar == JarId::ORIGINAL).map(|s| s.jar).collect();
        let mut empty = vec![];
        for i in 0..self.spaces.len() {
            if self.spaces[i].private || self.spaces[i].jar == JarId::ORIGINAL {
                continue;
            }
            let name = self.spaces[i].name.trim().to_lowercase();
            let found = map.spaces.iter().find(|(n, j)| n.trim().to_lowercase() == name && *j != 0 && on_disk.contains(j) && !used.contains(&JarId(*j)));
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
            let found = map.archived.iter().find(|(a, j)| *a == id && *j != 0 && on_disk.contains(j) && !used.contains(&JarId(*j)));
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
        let empty = lost.adopt_jar_map(&JarMap { spaces: vec![("Personal".into(), 0), ("Bank".into(), 1)], archived: vec![] }, &[1]);
        assert_eq!(empty, vec!["Work".to_string()]);
        assert_eq!(lost.spaces[1].jar, JarId(2), "Work starts empty, never in Bank's jar 1");
        assert!(lost.check().is_empty(), "{:?}", lost.check());
        // A mapped jar whose folder is gone is not taken back: a fresh number above the folders.
        let mut gone = Browser::first_run(&["Personal".into(), "Work".into()]);
        let empty = gone.adopt_jar_map(&JarMap { spaces: vec![("Work".into(), 5)], archived: vec![] }, &[7]);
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
                        let saved = crate::session::save(&b, &[]);
                        let json = serde_json::to_string(&saved).unwrap();
                        b = crate::session::restore(&serde_json::from_str(&json).unwrap()).unwrap().0;
                        assert!(b.jar_seeds.is_empty(), "a save with jars seeds nothing");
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
