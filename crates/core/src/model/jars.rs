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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JarPlan {
    pub keep: Vec<JarId>,
    pub seed: Vec<JarId>,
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
    pub fn renew_jar(&mut self, space: SpaceId) -> Result<(JarId, JarId), Refused> {
        let s = self.space(space).ok_or(Refused::NoSuchSpace)?;
        if s.private {
            return Err(Refused::AcrossPrivate);
        }
        let old = s.jar;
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
        JarPlan { keep: self.jars_in_use(), seed: self.jar_seeds.clone() }
    }

    /// Puts a save's jars back: `spaces` for the normal spaces in order, `archived` for the
    /// archived ones, `next` the saved counter (0 in a save from before jars).
    ///
    /// A save from before jars (every one `None`, `next` 0) is an upgrade: the first space keeps
    /// the original profile and the others get jars numbered in order, each listed in
    /// [`Browser::jar_seeds`] to start as a copy of the original profile. The numbers are the
    /// same on every start, so a crash before the next save copies nothing twice. A jar missing
    /// or named twice in a newer save gets a fresh, empty jar.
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
        assert_eq!(b.renew_jar(p), Ok((JarId::ORIGINAL, JarId(2))));
        assert_eq!(b.space_jar(w), Some(JarId(1)));
        assert!(b.check().is_empty(), "{:?}", b.check());
    }

    #[test]
    fn an_undone_snapshot_never_takes_a_jar_number_or_a_cleared_jar_back() {
        let (b, p, _) = two();
        let mut older = b.clone();
        let mut b = b;
        b.renew_jar(p).unwrap(); // Personal: jar 2
        b.new_space("Later"); // jar 3
        older.carry_jars_from(&b);
        assert_eq!(older.space_jar(p), Some(JarId(2)));
        assert_eq!(older.new_space("Next").0, older.spaces.last().unwrap().id.0);
        assert_eq!(older.spaces.last().unwrap().jar, JarId(4), "jar 3 was given out already");
        assert!(older.check().is_empty(), "{:?}", older.check());
    }

    #[test]
    fn an_upgrade_keeps_the_original_profile_first_and_seeds_the_rest_the_same_way_every_time() {
        for _ in 0..2 {
            let (mut b, p, w) = two();
            b.restore_jars(&[None, None], &[], 0);
            assert_eq!((b.space_jar(p), b.space_jar(w)), (Some(JarId::ORIGINAL), Some(JarId(1))));
            assert_eq!(b.jar_plan(), JarPlan { keep: vec![JarId(0), JarId(1)], seed: vec![JarId(1)] });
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
    }
}
