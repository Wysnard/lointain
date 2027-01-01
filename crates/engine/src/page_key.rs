//! Which page the app and the engine speak of, and what kind of page it is. Where a key has to be
//! a number (the recorded traces, the atomic a page's CEF handlers read), only this module and
//! the engine's own code know which: outside, a page is made from a [`TabId`] or from a kind.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use lointain_core::{HeldPage, TabId};
use serde::{Deserialize, Serialize};

/// A page. The variants are in the order of their numbers, so sorted lists and maps keep theirs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(from = "Number", into = "Number")]
pub enum PageKey {
    /// A tab of the model's.
    Tab(TabId),
    /// The app closed it and Chromium is still taking it apart: nothing it says counts.
    Closing,
    /// A closed tab's page, kept until its downloads end. The engine numbers them.
    Lingering(u64),
    /// A closed tab's page, kept to come back ([`crate::Command::HoldTab`]).
    Held(HeldPage),
    /// A Link Preview, or the small window of a link from outside. The app numbers them.
    Preview(u64),
    /// Chromium's extension manager in another jar, where the first Space's extensions are made to
    /// match (`lointain_core::ext_mirror`). Never shown.
    Mirror,
    /// Clears Chromium's own history, one profile after another (`lointain_core::history_sweep`).
    /// Never shown.
    Sweeper,
    /// Chromium's own extension manager, which Settings → Extensions drives through DevTools, so
    /// that every change is made and enforced by Chromium. Never shown.
    Manager,
    /// A hidden window of Chrome's normal type, made when an extension popup opens so extensions
    /// asking for one find it. It shows only once an extension opens a tab in it.
    Anchor,
    /// The extension popup panel.
    Popover,
    /// A browser Chromium made on its own (an extension's `chrome.tabs.create`, "new window"): its
    /// page becomes a tab and its window closes.
    Stray,
    /// Every popup window (sign-in, DevTools, extension windows). Not a tab.
    Popup,
}

// The first number of each range; the single pages count down from the last one.
const CLOSING: u64 = LINGERING - 1;
const LINGERING: u64 = 1 << 60;
const HELD: u64 = 3 << 59;
const PREVIEW: u64 = 1 << 61;
const POPUP: u64 = u64::MAX;
const STRAY: u64 = POPUP - 1;
const POPOVER: u64 = POPUP - 2;
const ANCHOR: u64 = POPUP - 3;
const MANAGER: u64 = POPUP - 4;
const SWEEPER: u64 = POPUP - 5;
const MIRROR: u64 = POPUP - 6;

/// A key as a trace or the shared atomic holds it.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Number(u64);

impl From<Number> for PageKey {
    fn from(Number(n): Number) -> Self {
        match n {
            POPUP => Self::Popup,
            STRAY => Self::Stray,
            POPOVER => Self::Popover,
            ANCHOR => Self::Anchor,
            MANAGER => Self::Manager,
            SWEEPER => Self::Sweeper,
            MIRROR => Self::Mirror,
            PREVIEW.. => Self::Preview(n - PREVIEW),
            HELD.. => Self::Held(HeldPage(n - HELD)),
            LINGERING.. => Self::Lingering(n - LINGERING),
            CLOSING => Self::Closing,
            _ => Self::Tab(TabId(n)),
        }
    }
}

impl From<PageKey> for Number {
    fn from(key: PageKey) -> Number {
        Number(match key {
            // A tab numbered where another kind is would be read as one: it gets no tab's number.
            PageKey::Tab(id) => if id.0 < CLOSING { id.0 } else { 0 },
            PageKey::Closing => CLOSING,
            PageKey::Lingering(n) => LINGERING + n,
            PageKey::Held(page) => HELD + page.0,
            PageKey::Preview(n) => PREVIEW + n,
            PageKey::Mirror => MIRROR,
            PageKey::Sweeper => SWEEPER,
            PageKey::Manager => MANAGER,
            PageKey::Anchor => ANCHOR,
            PageKey::Popover => POPOVER,
            PageKey::Stray => STRAY,
            PageKey::Popup => POPUP,
        })
    }
}

impl From<TabId> for PageKey {
    fn from(id: TabId) -> Self {
        Self::Tab(id)
    }
}

impl From<HeldPage> for PageKey {
    fn from(page: HeldPage) -> Self {
        Self::Held(page)
    }
}

/// Tab `n`'s page.
#[cfg(test)]
pub(crate) const fn tab(n: u64) -> PageKey {
    PageKey::Tab(TabId(n))
}

/// The number, as logs print it.
impl std::fmt::Display for PageKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Number::from(*self).0.fmt(f)
    }
}

impl PageKey {
    /// The tab whose page this is, if it is a tab's.
    pub fn tab(self) -> Option<TabId> {
        match self {
            Self::Tab(id) => Some(id),
            _ => None,
        }
    }

    pub fn is_held(self) -> bool {
        matches!(self, Self::Held(_))
    }

    pub fn is_preview(self) -> bool {
        matches!(self, Self::Preview(_))
    }

    /// The app has closed the page: its callbacks tell no news of it, and touch nothing kept
    /// under the key it had.
    pub(crate) fn is_silenced(self) -> bool {
        match self {
            Self::Closing | Self::Lingering(_) => true,
            Self::Tab(_) | Self::Held(_) | Self::Preview(_) | Self::Mirror | Self::Sweeper | Self::Manager | Self::Anchor | Self::Popover | Self::Stray | Self::Popup => false,
        }
    }

    /// A page of the app's own that nobody sees: its driver opens one, waits for its `Closed`,
    /// and may open the next under the same key.
    pub(crate) fn is_hidden_helper(self) -> bool {
        match self {
            Self::Mirror | Self::Sweeper | Self::Manager => true,
            Self::Tab(_) | Self::Closing | Self::Lingering(_) | Self::Held(_) | Self::Preview(_) | Self::Anchor | Self::Popover | Self::Stray | Self::Popup => false,
        }
    }
}

/// A page's key as its CEF handlers hold it: a move to another key changes it under them.
#[derive(Clone)]
pub(crate) struct SharedKey(Arc<AtomicU64>);

impl SharedKey {
    pub(crate) fn new(key: PageKey) -> Self {
        Self(Arc::new(AtomicU64::new(Number::from(key).0)))
    }

    pub(crate) fn get(&self) -> PageKey {
        Number(self.0.load(Ordering::Relaxed)).into()
    }

    pub(crate) fn set(&self, key: PageKey) {
        self.0.store(Number::from(key).0, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers the traces hold read as the same kinds and write back unchanged, and a tab's
    /// number that falls among them is written as no tab's.
    #[test]
    fn a_key_and_its_number_keep_the_kind() {
        let keys = [PageKey::Tab(TabId(7)), PageKey::Closing, PageKey::Lingering(1), PageKey::Held(HeldPage(1)), PageKey::Preview(0), PageKey::Mirror, PageKey::Sweeper, PageKey::Manager, PageKey::Anchor, PageKey::Popover, PageKey::Stray, PageKey::Popup];
        let number = |key: PageKey| Number::from(key).0;
        for key in keys {
            assert_eq!(PageKey::from(Number(number(key))), key);
        }
        assert!(keys.is_sorted() && keys.map(number).is_sorted(), "the order of the variants is the order of the numbers");
        let line = r#"{"Closed":1729382256910270465}"#;
        let got: crate::Event = serde_json::from_str(line).unwrap();
        assert_eq!(got, crate::Event::Closed(PageKey::Held(HeldPage(1))));
        assert_eq!(serde_json::to_string(&got).unwrap(), line);
        let aimed_at_the_manager = PageKey::Tab(TabId(MANAGER));
        assert_eq!(number(aimed_at_the_manager), 0);
    }
}
