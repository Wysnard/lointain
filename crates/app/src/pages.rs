//! App-side runtime page state (`Pages`), scoped explicitly to page lifetime.
//!
//! Each open tab's live Chromium page owns its cookie jar (`Option<JarId>`), navigation
//! availability (`Nav`), security status (`bool`), recovery screen (`RecoveryState`), pending
//! navigation URL (`String`), zoom level (`ZoomLevel`), transient-download flag, and in-flight
//! sign-in hint requests (`hint_questions`). Holding all nine inside [`Pages`] means sleeping,
//! holding, swapping, or forgetting a tab drops or replaces its entire page record atomically —
//! preventing stale `recovery`, `zoom`, `secure`, `pending`, `transient_download`, or
//! `hint_questions` entries from ever leaking onto another page.
//!
//! Two distinct lifetimes are modelled explicitly by [`PageEntry`]:
//! - [`PageEntry::Live`]: a real Chromium page exists for the tab (formerly `created` +
//!   `page_jars` plus the 7 scattered per-page maps). Presence of `Live` IS live-page ownership,
//!   so `is_live(id)` and `jar(id).is_some()` can never drift.
//! - [`PageEntry::Detached`]: page-shaped UI metadata attached with NO live Chromium page (used
//!   by headless scenes/tests where `engine_live == false`, and by pre-`Event::Ready` navigations
//!   or recovery retries before `CreateTab` runs). `is_live(id)` stays `false` so
//!   `ensure_engine_tab` still creates the Chromium page once live and `sleep::is_dormant` stays
//!   accurate.
//!
//! Tab-lifetime state (`favicons`, `favicon_origin`, `hinted`, `audio` mute, `sleep` metadata,
//! `hover_preview` cache) and download-lifetime state (`download_jars`) deliberately live outside
//! `Pages` because they must survive sleeping or tab closure.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};

use lointain_core::{JarId, TabId};

use crate::recovery::RecoveryState;
use crate::state::Nav;
use crate::zoom::ZoomLevel;

/// Page-scoped runtime metadata reported by Chromium (or seeded in headless scenes).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageMeta {
    pub nav: Option<Nav>,
    pub secure: Option<bool>,
    pub recovery: Option<RecoveryState>,
    pub pending: Option<String>,
    pub zoom: Option<ZoomLevel>,
    /// Tab opened automatically by a `target="_blank"` link or download Retry that has not yet
    /// loaded a real page; if it immediately starts a download, it closes automatically.
    pub transient_download: bool,
}

impl PageMeta {
    pub fn is_empty(&self) -> bool {
        self.nav.is_none()
            && self.secure.is_none()
            && self.recovery.is_none()
            && self.pending.is_none()
            && self.zoom.is_none()
            && !self.transient_download
    }
}

/// One tab's live Chromium page record: exists iff Chromium currently owns a browser for `TabId`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LivePage {
    /// The cookie jar this page was created in (`None`: the private session's jar).
    pub jar: Option<JarId>,
    pub meta: PageMeta,
}

impl LivePage {
    pub fn restored(jar: Option<JarId>, nav: Option<Nav>, secure: Option<bool>, zoom: Option<ZoomLevel>) -> Self {
        Self {
            jar,
            meta: PageMeta {
                nav,
                secure,
                recovery: None,
                pending: None,
                zoom,
                transient_download: false,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PageEntry {
    Live(LivePage),
    Detached(PageMeta),
}

impl PageEntry {
    fn is_live(&self) -> bool {
        matches!(self, Self::Live(_))
    }

    fn meta(&self) -> &PageMeta {
        match self {
            Self::Live(p) => &p.meta,
            Self::Detached(m) => m,
        }
    }

    fn meta_mut(&mut self) -> &mut PageMeta {
        match self {
            Self::Live(p) => &mut p.meta,
            Self::Detached(m) => m,
        }
    }
}

/// Cohesive container for all app-side runtime page state.
#[derive(Default)]
pub struct Pages {
    entries: HashMap<TabId, PageEntry>,
    /// Reverse index of in-flight `CookiesElsewhere` sign-in hint requests (`req -> tab`).
    /// Automatically purged whenever a tab's page record is dropped, taken, or replaced.
    hint_questions: HashMap<u64, TabId>,
}

impl Pages {
    // ---- live-page lifecycle ---------------------------------------------------------------

    /// Marks `id` as owning a live Chromium page in `jar`.
    ///
    /// - If `id` held pre-page/headless [`PageEntry::Detached`] metadata (such as a pre-`Ready`
    ///   pending URL, transient-download flag, or retrying recovery state), upgrades that metadata
    ///   into the new [`LivePage`].
    /// - If `id` was already live, replaces the old live page with a clean [`LivePage`] and purges
    ///   its pending hint requests so stale live-page fields never leak across replacement.
    pub fn attach_live(&mut self, id: TabId, jar: Option<JarId>) {
        let was_live = match self.entries.entry(id) {
            Entry::Occupied(mut occ) => match occ.get_mut() {
                PageEntry::Detached(meta) => {
                    let meta = std::mem::take(meta);
                    *occ.get_mut() = PageEntry::Live(LivePage { jar, meta });
                    false
                }
                PageEntry::Live(page) => {
                    *page = LivePage { jar, meta: PageMeta::default() };
                    true
                }
            },
            Entry::Vacant(vac) => {
                vac.insert(PageEntry::Live(LivePage { jar, meta: PageMeta::default() }));
                false
            }
        };
        if was_live {
            self.purge_hints(id);
        }
    }

    /// Atomically installs a restored [`LivePage`] (e.g., promoted from `HeldPages`), replacing
    /// any existing live or detached record and purging any pending hint requests for `id`.
    pub fn install_live(&mut self, id: TabId, page: LivePage) {
        self.purge_hints(id);
        self.entries.insert(id, PageEntry::Live(page));
    }

    /// Atomically removes and returns `id`'s live Chromium page record, purging all pending hint
    /// requests for `id`. Returns `None` (leaving any detached headless metadata untouched) when
    /// `id` does not currently own a live Chromium page.
    pub fn take_live(&mut self, id: TabId) -> Option<LivePage> {
        let Entry::Occupied(occ) = self.entries.entry(id) else {
            return None;
        };
        if !occ.get().is_live() {
            return None;
        }
        let page = match occ.remove() {
            PageEntry::Live(page) => page,
            PageEntry::Detached(_) => unreachable!("checked is_live above"),
        };
        self.purge_hints(id);
        Some(page)
    }

    /// Removes all page-lifetime state for `id` (live OR detached) and purges its pending hint
    /// requests. Used by `forget_tab`.
    pub fn remove(&mut self, id: TabId) {
        self.entries.remove(&id);
        self.purge_hints(id);
    }

    /// Drops every live page record and purges their hint requests (test helper).
    #[cfg(test)]
    pub(crate) fn clear_live(&mut self) {
        self.retain_live(|_| false);
    }

    /// Retains only live pages satisfying `keep`, dropping all other live pages and purging their
    /// hint requests while sparing detached entries (test helper).
    #[cfg(test)]
    pub(crate) fn retain_live(&mut self, mut keep: impl FnMut(TabId) -> bool) {
        let mut dropped = Vec::new();
        self.entries.retain(|&id, e| {
            if e.is_live() && !keep(id) {
                dropped.push(id);
                false
            } else {
                true
            }
        });
        if !dropped.is_empty() && !self.hint_questions.is_empty() {
            self.hint_questions.retain(|_, t| !dropped.contains(t));
        }
    }

    // ---- live-page queries -----------------------------------------------------------------

    /// True iff `id` currently owns a live Chromium page.
    pub fn is_live(&self, id: TabId) -> bool {
        self.entries.get(&id).is_some_and(PageEntry::is_live)
    }

    /// True iff at least one tab owns a live Chromium page (test inspection).
    #[doc(hidden)]
    pub fn has_live(&self) -> bool {
        self.entries.values().any(PageEntry::is_live)
    }

    /// Number of tabs currently owning a live Chromium page (test inspection).
    #[doc(hidden)]
    pub fn live_count(&self) -> usize {
        self.entries.values().filter(|e| e.is_live()).count()
    }

    /// Iterates every `TabId` that currently owns a live Chromium page.
    pub fn live_tabs(&self) -> impl Iterator<Item = TabId> + '_ {
        self.entries.iter().filter_map(|(&id, e)| e.is_live().then_some(id))
    }

    /// Iterates `(TabId, Option<JarId>)` for every live Chromium page.
    pub fn live_jars(&self) -> impl Iterator<Item = (TabId, Option<JarId>)> + '_ {
        self.entries.iter().filter_map(|(&id, e)| match e {
            PageEntry::Live(p) => Some((id, p.jar)),
            PageEntry::Detached(_) => None,
        })
    }

    /// Cookie jar of `id`'s live Chromium page: `Some(Some(jar))` for a normal Space jar,
    /// `Some(None)` for the private session's jar, or `None` when `id` has no live Chromium page.
    pub fn jar(&self, id: TabId) -> Option<Option<JarId>> {
        match self.entries.get(&id) {
            Some(PageEntry::Live(p)) => Some(p.jar),
            _ => None,
        }
    }

    /// Test-only helper: overrides the recorded cookie jar on an already-live page to simulate a
    /// stale-jar page before `rehome_pages` / `ensure_engine_tab`. Returns `false` if not live.
    #[doc(hidden)]
    pub fn set_live_jar_for_test(&mut self, id: TabId, jar: Option<JarId>) -> bool {
        match self.entries.get_mut(&id) {
            Some(PageEntry::Live(p)) => {
                p.jar = jar;
                true
            }
            _ => false,
        }
    }

    /// Distinct non-original cookie jars currently hosting at least one live Chromium page.
    pub fn open_non_original_jars(&self) -> BTreeSet<u64> {
        self.live_jars()
            .filter_map(|(_, jar)| jar.map(|j| j.0))
            .filter(|&j| j != 0)
            .collect()
    }

    /// True iff `Pages` holds ANY entry (live or detached) or pending hint request for `id`
    /// (test inspection).
    #[doc(hidden)]
    pub fn has_any_state(&self, id: TabId) -> bool {
        self.entries.contains_key(&id) || self.has_hint_question_for(id)
    }

    // ---- page metadata accessors -----------------------------------------------------------

    /// Read-only view of `id`'s page metadata (live or detached) in a single lookup.
    pub fn meta(&self, id: TabId) -> Option<&PageMeta> {
        self.entries.get(&id).map(PageEntry::meta)
    }

    fn meta_mut_or_detached(&mut self, id: TabId) -> &mut PageMeta {
        self.entries
            .entry(id)
            .or_insert_with(|| PageEntry::Detached(PageMeta::default()))
            .meta_mut()
    }

    fn update_existing_meta(&mut self, id: TabId, f: impl FnOnce(&mut PageMeta)) {
        if let Entry::Occupied(mut occ) = self.entries.entry(id) {
            f(occ.get_mut().meta_mut());
            if matches!(occ.get(), PageEntry::Detached(m) if m.is_empty()) {
                occ.remove();
            }
        }
    }

    pub fn nav(&self, id: TabId) -> Option<Nav> {
        self.meta(id).and_then(|m| m.nav)
    }

    pub fn set_nav(&mut self, id: TabId, nav: Nav) {
        self.meta_mut_or_detached(id).nav = Some(nav);
    }

    pub fn secure(&self, id: TabId) -> Option<bool> {
        self.meta(id).and_then(|m| m.secure)
    }

    pub fn set_secure(&mut self, id: TabId, secure: bool) {
        self.meta_mut_or_detached(id).secure = Some(secure);
    }

    pub fn recovery(&self, id: TabId) -> Option<&RecoveryState> {
        self.meta(id).and_then(|m| m.recovery.as_ref())
    }

    pub fn recovery_mut(&mut self, id: TabId) -> Option<&mut RecoveryState> {
        self.entries.get_mut(&id).and_then(|e| e.meta_mut().recovery.as_mut())
    }

    pub fn is_failed(&self, id: TabId) -> bool {
        self.recovery(id).is_some()
    }

    pub fn set_recovery(&mut self, id: TabId, rec: RecoveryState) {
        self.meta_mut_or_detached(id).recovery = Some(rec);
    }

    pub fn clear_recovery(&mut self, id: TabId) {
        self.update_existing_meta(id, |m| m.recovery = None);
    }

    pub fn pending(&self, id: TabId) -> Option<&str> {
        self.meta(id).and_then(|m| m.pending.as_deref())
    }

    pub fn has_pending(&self, id: TabId) -> bool {
        self.pending(id).is_some()
    }

    pub fn set_pending(&mut self, id: TabId, url: String) {
        self.meta_mut_or_detached(id).pending = Some(url);
    }

    pub fn clear_pending(&mut self, id: TabId) {
        self.update_existing_meta(id, |m| m.pending = None);
    }

    pub fn zoom(&self, id: TabId) -> Option<ZoomLevel> {
        self.meta(id).and_then(|m| m.zoom)
    }

    pub fn set_zoom(&mut self, id: TabId, zoom: ZoomLevel) {
        self.meta_mut_or_detached(id).zoom = Some(zoom);
    }

    pub fn clear_zoom(&mut self, id: TabId) {
        self.update_existing_meta(id, |m| m.zoom = None);
    }

    pub fn is_transient_download(&self, id: TabId) -> bool {
        self.meta(id).is_some_and(|m| m.transient_download)
    }

    pub fn mark_transient_download(&mut self, id: TabId) {
        self.meta_mut_or_detached(id).transient_download = true;
    }

    /// Clears `transient_download` for `id`, returning `true` if it had been marked.
    pub fn take_transient_download(&mut self, id: TabId) -> bool {
        let Entry::Occupied(mut occ) = self.entries.entry(id) else { return false };
        let was = std::mem::replace(&mut occ.get_mut().meta_mut().transient_download, false);
        if was && matches!(occ.get(), PageEntry::Detached(m) if m.is_empty()) {
            occ.remove();
        }
        was
    }

    // ---- in-flight sign-in hint questions --------------------------------------------------

    pub fn record_hint_question(&mut self, req: u64, id: TabId) {
        self.hint_questions.insert(req, id);
    }

    /// Consumes `(req, id)` iff `req` is currently open for `id`.
    pub fn take_hint_question(&mut self, req: u64, id: TabId) -> bool {
        if self.hint_questions.get(&req) == Some(&id) {
            self.hint_questions.remove(&req);
            true
        } else {
            false
        }
    }

    pub fn has_hint_question_for(&self, id: TabId) -> bool {
        self.hint_questions.values().any(|t| *t == id)
    }

    #[doc(hidden)]
    pub fn has_hint_question_req(&self, req: u64) -> bool {
        self.hint_questions.contains_key(&req)
    }

    #[doc(hidden)]
    pub fn hint_questions_empty(&self) -> bool {
        self.hint_questions.is_empty()
    }

    fn purge_hints(&mut self, id: TabId) {
        if !self.hint_questions.is_empty() {
            self.hint_questions.retain(|_, t| *t != id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_all_meta(p: &mut Pages, id: TabId, req: u64) {
        p.set_nav(id, Nav { back: true, forward: true });
        p.set_secure(id, true);
        p.set_recovery(id, RecoveryState::unavailable("https://example.test/"));
        p.set_pending(id, "https://example.test/next".into());
        p.set_zoom(id, ZoomLevel { percent: 150, can_in: true, can_out: true });
        p.mark_transient_download(id);
        p.record_hint_question(req, id);
    }

    #[test]
    fn live_and_detached_lifetimes_stay_distinct_and_jar_never_drifts() {
        let mut p = Pages::default();
        let t = TabId(10);

        // Headless / pre-page metadata does NOT mark the tab live or assign a jar.
        p.set_recovery(t, RecoveryState::unavailable("https://detached.test/"));
        p.set_pending(t, "https://detached.test/next".into());
        assert!(!p.is_live(t));
        assert_eq!(p.jar(t), None);
        assert_eq!(p.live_count(), 0);
        assert!(p.is_failed(t));
        assert_eq!(p.pending(t), Some("https://detached.test/next"));

        // `take_live` on a detached entry returns None and leaves detached metadata intact.
        assert!(p.take_live(t).is_none());
        assert!(p.is_failed(t));
        assert!(!p.set_live_jar_for_test(t, Some(JarId(5))), "detached entry cannot change live jar");

        // Clearing every field on a detached entry prunes the empty shell.
        p.clear_recovery(t);
        p.clear_pending(t);
        assert!(!p.has_any_state(t));

        // Pre-page detached metadata (e.g. retrying recovery, pre-Ready pending, or transient
        // download) carries cleanly into `attach_live`.
        let mut rec = RecoveryState::unavailable("https://retry.test/");
        rec.retrying = true;
        p.set_recovery(t, rec.clone());
        p.set_pending(t, "https://retry.test/".into());
        p.mark_transient_download(t);
        p.attach_live(t, Some(JarId(2)));
        assert!(p.is_live(t));
        assert_eq!(p.jar(t), Some(Some(JarId(2))));
        assert_eq!(p.recovery(t), Some(&rec));
        assert_eq!(p.pending(t), Some("https://retry.test/"));
        assert!(p.is_transient_download(t));
        assert_eq!(p.open_non_original_jars(), BTreeSet::from([2]));
        assert!(p.set_live_jar_for_test(t, Some(JarId(4))));
        assert_eq!(p.open_non_original_jars(), BTreeSet::from([4]));
    }

    #[test]
    fn take_live_and_remove_atomically_clear_all_nine_fields_and_spare_other_tabs() {
        let mut p = Pages::default();
        let (a, b) = (TabId(1), TabId(2));
        p.attach_live(a, Some(JarId(1)));
        p.attach_live(b, None); // private jar
        seed_all_meta(&mut p, a, 101);
        seed_all_meta(&mut p, b, 202);

        let taken = p.take_live(a).expect("live page taken");
        assert_eq!(taken.jar, Some(JarId(1)));
        assert_eq!(taken.meta.nav, Some(Nav { back: true, forward: true }));
        assert_eq!(taken.meta.secure, Some(true));
        assert!(taken.meta.recovery.is_some());
        assert_eq!(taken.meta.pending.as_deref(), Some("https://example.test/next"));
        assert_eq!(taken.meta.zoom, Some(ZoomLevel { percent: 150, can_in: true, can_out: true }));
        assert!(taken.meta.transient_download);

        // Zero residual state for `a`, including reverse-indexed hint questions.
        assert!(!p.has_any_state(a));
        assert!(!p.is_live(a));
        assert_eq!(p.jar(a), None);
        assert!(!p.take_hint_question(101, a));

        // `b` is completely untouched.
        assert!(p.is_live(b));
        assert_eq!(p.jar(b), Some(None));
        assert!(p.has_hint_question_req(202));
        assert!(p.is_failed(b));

        // `remove` clears `b` (and also clears detached entries).
        p.remove(b);
        assert!(!p.has_any_state(b));
        assert!(p.hint_questions_empty());

        let c = TabId(3);
        seed_all_meta(&mut p, c, 303);
        assert!(!p.is_live(c));
        p.remove(c);
        assert!(!p.has_any_state(c));
    }

    #[test]
    fn install_live_and_live_reattach_replace_atomically_without_leaking_stale_fields() {
        let mut p = Pages::default();
        let t = TabId(7);
        p.attach_live(t, Some(JarId(1)));
        seed_all_meta(&mut p, t, 701);

        // Replacing via `install_live` (e.g. Undo restoring an older held page with empty meta)
        // must drop recovery, zoom, secure, pending, transient_download, and hint_questions.
        p.install_live(t, LivePage::restored(Some(JarId::ORIGINAL), None, None, None));
        assert!(p.is_live(t));
        assert_eq!(p.jar(t), Some(Some(JarId::ORIGINAL)));
        assert_eq!(p.nav(t), None);
        assert_eq!(p.secure(t), None);
        assert_eq!(p.recovery(t), None);
        assert_eq!(p.pending(t), None);
        assert_eq!(p.zoom(t), None);
        assert!(!p.is_transient_download(t));
        assert!(!p.has_hint_question_for(t));

        // Re-attaching over an already-live page starts clean and purges stale hints.
        seed_all_meta(&mut p, t, 702);
        p.attach_live(t, Some(JarId(3)));
        assert_eq!(p.jar(t), Some(Some(JarId(3))));
        assert_eq!(p.nav(t), None);
        assert_eq!(p.secure(t), None);
        assert_eq!(p.recovery(t), None);
        assert_eq!(p.pending(t), None);
        assert_eq!(p.zoom(t), None);
        assert!(!p.is_transient_download(t));
        assert!(!p.has_hint_question_req(702));
    }

    #[test]
    fn hint_question_preconditions_and_bounded_random_invariants() {
        let mut p = Pages::default();
        let (a, b) = (TabId(1), TabId(2));
        p.attach_live(a, Some(JarId(1)));
        p.record_hint_question(55, a);
        assert!(!p.take_hint_question(55, b), "wrong tab must not consume req");
        assert!(p.has_hint_question_req(55));
        assert!(p.take_hint_question(55, a), "matching tab consumes req once");
        assert!(!p.take_hint_question(55, a), "second take fails");

        // Bounded deterministic sequence checking structural invariants at every step.
        let mut rng: u64 = 0xA2_9E37_79B9;
        let tabs = [TabId(1), TabId(2), TabId(3), TabId(4)];
        for step in 0..300u64 {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let id = tabs[(rng >> 32) as usize % tabs.len()];
            match (rng >> 40) % 12 {
                0 => p.attach_live(id, Some(JarId(step % 3))),
                1 => p.attach_live(id, None),
                2 => p.install_live(id, LivePage::restored(Some(JarId(step % 2)), Some(Nav { back: true, forward: false }), Some(true), None)),
                3 => { let _ = p.take_live(id); }
                4 => p.remove(id),
                5 => p.set_nav(id, Nav { back: true, forward: false }),
                6 => p.clear_pending(id),
                7 => p.set_recovery(id, RecoveryState::unavailable("https://x.test/")),
                8 => p.clear_recovery(id),
                9 => p.set_pending(id, "https://p.test/".into()),
                10 => {
                    p.set_zoom(id, ZoomLevel { percent: 125, can_in: true, can_out: true });
                    p.clear_zoom(id);
                }
                _ => p.record_hint_question(step + 1000, id),
            }
            for &tid in &tabs {
                assert_eq!(p.is_live(tid), p.jar(tid).is_some(), "step {step}: is_live == jar.is_some");
                if let Some(PageEntry::Detached(m)) = p.entries.get(&tid) {
                    assert!(!m.is_empty(), "step {step}: no empty detached shell for {tid:?}");
                }
            }
            assert_eq!(p.live_count(), p.live_tabs().count());
            assert_eq!(p.has_live(), p.live_count() > 0);
        }
        // `retain_live` and `clear_live` drop live pages and purge their hints while sparing detached entries.
        p.attach_live(TabId(1), Some(JarId(1)));
        p.attach_live(TabId(2), Some(JarId(2)));
        p.record_hint_question(9001, TabId(1));
        p.record_hint_question(9002, TabId(2));
        p.remove(TabId(3));
        p.set_pending(TabId(3), "https://detached.keep/".into());
        p.retain_live(|id| id == TabId(1));
        assert!(p.is_live(TabId(1)));
        assert!(!p.is_live(TabId(2)));
        assert!(!p.has_hint_question_req(9002));
        assert_eq!(p.pending(TabId(3)), Some("https://detached.keep/"));
        p.clear_live();
        assert!(!p.has_live());
        assert!(!p.has_hint_question_req(9001));
        assert_eq!(p.pending(TabId(3)), Some("https://detached.keep/"));

        // Liveness: removing every tab reclaims all state completely.
        for &tid in &tabs {
            p.remove(tid);
            assert!(!p.has_any_state(tid));
        }
        assert!(!p.has_live());
        assert!(p.hint_questions_empty());
    }
}
