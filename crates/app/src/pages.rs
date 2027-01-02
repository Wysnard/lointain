//! What the app knows of each tab's page ([`Pages`]). It is dropped with the page: sleeping,
//! holding, swapping or forgetting a tab takes the whole record, so nothing of one page shows on
//! the next.
//!
//! A record with no live page holds what was set before Chromium made one (an address before
//! `Event::Ready`, a retry) or in a headless scene. [`Pages::is_live`] stays false for it, so the
//! page is still made later.
//!
//! What a tab keeps while it sleeps (icon, mute, hint shown) and a download's jar live elsewhere.

use std::collections::{BTreeSet, HashMap};

use lointain_core::{JarId, TabId};

use crate::recovery::RecoveryState;
use crate::state::Nav;
use crate::zoom::ZoomLevel;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageMeta {
    pub nav: Option<Nav>,
    pub secure: Option<bool>,
    pub recovery: Option<RecoveryState>,
    pub pending: Option<String>,
    pub zoom: Option<ZoomLevel>,
    /// Opened by a `target="_blank"` link or a download's Retry, with no page loaded yet: if it
    /// starts a download, the tab closes by itself.
    pub transient_download: bool,
    /// The sign-in hint questions (`CookiesElsewhere`) asked for this page and not answered.
    hint_questions: Vec<u64>,
}

/// A live page taken off its tab, or to be put on one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LivePage {
    /// The cookie jar this page was created in (`None`: the private session's jar).
    pub jar: Option<JarId>,
    pub meta: PageMeta,
}

impl LivePage {
    pub fn restored(jar: Option<JarId>, nav: Option<Nav>, secure: Option<bool>, zoom: Option<ZoomLevel>) -> Self {
        Self { jar, meta: PageMeta { nav, secure, zoom, ..Default::default() } }
    }
}

#[derive(Default)]
struct Entry {
    /// The jar of the Chromium page, while there is one.
    live: Option<Option<JarId>>,
    meta: PageMeta,
}

#[derive(Default)]
pub struct Pages {
    entries: HashMap<TabId, Entry>,
}

impl Pages {
    // ---- live pages ------------------------------------------------------------------------

    /// `id` has a Chromium page in `jar` now. It takes over what was set before it was made; over
    /// another live page it starts clean.
    pub fn attach_live(&mut self, id: TabId, jar: Option<JarId>) {
        let e = self.entries.entry(id).or_default();
        if e.live.replace(jar).is_some() {
            e.meta = PageMeta::default();
        }
    }

    /// Puts a kept page on `id`, in place of whatever was there.
    pub fn install_live(&mut self, id: TabId, page: LivePage) {
        self.entries.insert(id, Entry { live: Some(page.jar), meta: page.meta });
    }

    /// Takes `id`'s live page off it. With none, what was set before one is made stays.
    pub fn take_live(&mut self, id: TabId) -> Option<LivePage> {
        let jar = self.jar(id)?;
        self.entries.remove(&id).map(|e| LivePage { jar, meta: e.meta })
    }

    pub fn remove(&mut self, id: TabId) {
        self.entries.remove(&id);
    }

    #[cfg(test)]
    pub(crate) fn retain_live(&mut self, mut keep: impl FnMut(TabId) -> bool) {
        self.entries.retain(|&id, e| e.live.is_none() || keep(id));
    }

    pub fn is_live(&self, id: TabId) -> bool {
        self.jar(id).is_some()
    }

    #[doc(hidden)]
    pub fn has_live(&self) -> bool {
        self.live_count() > 0
    }

    #[doc(hidden)]
    pub fn live_count(&self) -> usize {
        self.live_tabs().count()
    }

    pub fn live_tabs(&self) -> impl Iterator<Item = TabId> + '_ {
        self.live_jars().map(|(id, _)| id)
    }

    pub fn live_jars(&self) -> impl Iterator<Item = (TabId, Option<JarId>)> + '_ {
        self.entries.iter().filter_map(|(&id, e)| Some((id, e.live?)))
    }

    /// The jar of `id`'s live page: `Some(None)` is the private session's, `None` no live page.
    pub fn jar(&self, id: TabId) -> Option<Option<JarId>> {
        self.entries.get(&id)?.live
    }

    /// The jars with a live page, but the first Space's.
    pub fn open_non_original_jars(&self) -> BTreeSet<u64> {
        self.live_jars().filter_map(|(_, jar)| jar.map(|j| j.0)).filter(|&j| j != 0).collect()
    }

    #[doc(hidden)]
    pub fn has_any_state(&self, id: TabId) -> bool {
        self.entries.get(&id).is_some_and(|e| e.live.is_some() || e.meta != PageMeta::default())
    }

    // ---- what is known of a page -----------------------------------------------------------

    pub fn meta(&self, id: TabId) -> Option<&PageMeta> {
        self.entries.get(&id).map(|e| &e.meta)
    }

    fn meta_mut(&mut self, id: TabId) -> &mut PageMeta {
        &mut self.entries.entry(id).or_default().meta
    }

    /// As [`Self::meta_mut`], with no record made for a tab that has none.
    fn known_mut(&mut self, id: TabId) -> Option<&mut PageMeta> {
        self.entries.get_mut(&id).map(|e| &mut e.meta)
    }

    pub fn nav(&self, id: TabId) -> Option<Nav> {
        self.meta(id).and_then(|m| m.nav)
    }

    pub fn set_nav(&mut self, id: TabId, nav: Nav) {
        self.meta_mut(id).nav = Some(nav);
    }

    pub fn secure(&self, id: TabId) -> Option<bool> {
        self.meta(id).and_then(|m| m.secure)
    }

    pub fn set_secure(&mut self, id: TabId, secure: bool) {
        self.meta_mut(id).secure = Some(secure);
    }

    pub fn recovery(&self, id: TabId) -> Option<&RecoveryState> {
        self.meta(id).and_then(|m| m.recovery.as_ref())
    }

    pub fn recovery_mut(&mut self, id: TabId) -> Option<&mut RecoveryState> {
        self.known_mut(id).and_then(|m| m.recovery.as_mut())
    }

    pub fn is_failed(&self, id: TabId) -> bool {
        self.recovery(id).is_some()
    }

    pub fn set_recovery(&mut self, id: TabId, rec: RecoveryState) {
        self.meta_mut(id).recovery = Some(rec);
    }

    pub fn clear_recovery(&mut self, id: TabId) {
        if let Some(m) = self.known_mut(id) {
            m.recovery = None;
        }
    }

    pub fn pending(&self, id: TabId) -> Option<&str> {
        self.meta(id).and_then(|m| m.pending.as_deref())
    }

    pub fn has_pending(&self, id: TabId) -> bool {
        self.pending(id).is_some()
    }

    pub fn set_pending(&mut self, id: TabId, url: String) {
        self.meta_mut(id).pending = Some(url);
    }

    pub fn clear_pending(&mut self, id: TabId) {
        if let Some(m) = self.known_mut(id) {
            m.pending = None;
        }
    }

    pub fn zoom(&self, id: TabId) -> Option<ZoomLevel> {
        self.meta(id).and_then(|m| m.zoom)
    }

    pub fn set_zoom(&mut self, id: TabId, zoom: ZoomLevel) {
        self.meta_mut(id).zoom = Some(zoom);
    }

    pub fn clear_zoom(&mut self, id: TabId) {
        if let Some(m) = self.known_mut(id) {
            m.zoom = None;
        }
    }

    pub fn is_transient_download(&self, id: TabId) -> bool {
        self.meta(id).is_some_and(|m| m.transient_download)
    }

    pub fn mark_transient_download(&mut self, id: TabId) {
        self.meta_mut(id).transient_download = true;
    }

    /// Clears the mark; true if it was there.
    pub fn take_transient_download(&mut self, id: TabId) -> bool {
        self.known_mut(id).is_some_and(|m| std::mem::take(&mut m.transient_download))
    }

    // ---- sign-in hint questions in flight --------------------------------------------------

    pub fn record_hint_question(&mut self, req: u64, id: TabId) {
        self.meta_mut(id).hint_questions.push(req);
    }

    /// Takes question `req` if it was asked for `id`'s page.
    pub fn take_hint_question(&mut self, req: u64, id: TabId) -> bool {
        self.known_mut(id).is_some_and(|m| m.hint_questions.extract_if(.., |r| *r == req).next().is_some())
    }

    pub fn has_hint_question_for(&self, id: TabId) -> bool {
        self.meta(id).is_some_and(|m| !m.hint_questions.is_empty())
    }

    #[doc(hidden)]
    pub fn has_hint_question_req(&self, req: u64) -> bool {
        self.entries.values().any(|e| e.meta.hint_questions.contains(&req))
    }

    #[doc(hidden)]
    pub fn hint_questions_empty(&self) -> bool {
        self.entries.values().all(|e| e.meta.hint_questions.is_empty())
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
    fn what_is_set_before_a_page_is_made_marks_none_live_and_goes_to_the_page() {
        let mut p = Pages::default();
        let t = TabId(10);
        seed_all_meta(&mut p, t, 100);
        let before = p.meta(t).cloned();
        assert!(!p.is_live(t) && p.jar(t).is_none() && p.live_count() == 0);
        assert!(p.take_live(t).is_none());
        assert_eq!(p.meta(t).cloned(), before, "there was no live page to take");

        p.attach_live(t, Some(JarId(2)));
        assert_eq!(p.jar(t), Some(Some(JarId(2))));
        assert_eq!(p.meta(t).cloned(), before);
        p.attach_live(TabId(11), Some(JarId::ORIGINAL));
        p.attach_live(TabId(12), None);
        assert_eq!(p.open_non_original_jars(), BTreeSet::from([2]), "not the first Space's, nor the private one");
    }

    #[test]
    fn a_page_taken_or_removed_leaves_nothing_and_spares_other_tabs() {
        let mut p = Pages::default();
        let (a, b) = (TabId(1), TabId(2));
        p.attach_live(a, Some(JarId(1)));
        p.attach_live(b, None);
        seed_all_meta(&mut p, a, 101);
        seed_all_meta(&mut p, b, 202);

        let taken = p.take_live(a).expect("live page taken");
        assert_eq!(taken.jar, Some(JarId(1)));
        assert_eq!(taken.meta.nav, Some(Nav { back: true, forward: true }));
        assert_eq!(taken.meta.zoom.map(|z| z.percent), Some(150));
        assert!(!p.has_any_state(a) && !p.take_hint_question(101, a));

        assert_eq!(p.jar(b), Some(None), "the private session's jar");
        assert!(p.has_hint_question_req(202) && p.is_failed(b));
        p.remove(b);
        assert!(!p.has_any_state(b) && p.hint_questions_empty());
    }

    #[test]
    fn a_page_put_over_a_live_one_starts_clean() {
        let mut p = Pages::default();
        let t = TabId(7);
        p.attach_live(t, Some(JarId(1)));
        seed_all_meta(&mut p, t, 701);
        p.install_live(t, LivePage::restored(Some(JarId::ORIGINAL), None, None, None));
        assert_eq!((p.jar(t), p.meta(t)), (Some(Some(JarId::ORIGINAL)), Some(&PageMeta::default())));

        seed_all_meta(&mut p, t, 702);
        p.attach_live(t, Some(JarId(3)));
        assert_eq!((p.jar(t), p.meta(t)), (Some(Some(JarId(3))), Some(&PageMeta::default())));
    }

    #[test]
    fn a_hint_question_is_taken_once_and_by_its_own_tab() {
        let mut p = Pages::default();
        let (a, b) = (TabId(1), TabId(2));
        p.attach_live(a, Some(JarId(1)));
        p.attach_live(b, Some(JarId(1)));
        p.record_hint_question(55, a);
        p.record_hint_question(56, b);
        assert!(!p.take_hint_question(55, b));
        assert!(p.take_hint_question(55, a) && !p.take_hint_question(55, a));
        assert!(p.has_hint_question_for(b));
    }
}
