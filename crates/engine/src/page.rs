//! What the engine holds about one page, under the key it has now. [`rekey`] moves the whole
//! record and [`remove`] drops it, so a new fact needs no line in either.
//!
//! The page's window is not here: `TABS` is borrowed across AppKit calls, which can call back in.
//! Nothing here is: no closure given to these functions may call Chromium or AppKit.

use std::cell::RefCell;
use std::collections::HashMap;

use cef::{Browser, Registration};

use crate::{TabKey, is_silenced_key};

#[derive(Default)]
pub(crate) struct Page {
    /// The mute asked for, applied once the browser is up.
    pub muted: bool,
    /// The DevTools observer: at most one.
    pub observer: Option<Registration>,
    pub audio: crate::audio::TabAudioTracker,
    /// The last `(percent, can_in, can_out)` sent: none means 100%.
    pub zoom: Option<(u32, bool, bool)>,
    /// The link under the pointer, as last sent.
    pub link_status: Option<String>,
    /// A certificate or port error Chromium shows its own page for (`poke`'s `wait-loaded`).
    pub load_error: Option<String>,
    /// It uses the camera or the microphone.
    pub media_access: bool,
    /// Set while its site has not drawn.
    pub waiting: Option<crate::loading::WaitingPage>,
    /// The hidden tab an extension sees for this page: its browser id, and the last address given
    /// to it.
    pub shadow: Option<(i32, Browser, String)>,
    /// The window this page is the preview of.
    pub preview_host: Option<u32>,
}

thread_local! {
    static PAGES: RefCell<HashMap<TabKey, Page>> = RefCell::new(HashMap::new());
}

/// Writes to `key`'s record, made if need be. A closed page ([`is_silenced_key`]) has none.
pub(crate) fn update<R>(key: TabKey, f: impl FnOnce(&mut Page) -> R) -> Option<R> {
    if is_silenced_key(key) {
        return None;
    }
    PAGES.with(|p| Some(f(p.borrow_mut().entry(key).or_default())))
}

/// `key`'s record, when there is one.
pub(crate) fn existing<R>(key: TabKey, f: impl FnOnce(&mut Page) -> R) -> Option<R> {
    PAGES.with(|p| p.borrow_mut().get_mut(&key).map(f))
}

pub(crate) fn each(mut f: impl FnMut(TabKey, &mut Page)) {
    PAGES.with(|p| p.borrow_mut().iter_mut().for_each(|(&k, page)| f(k, page)));
}

/// The page goes by `to` now. Its preview window no longer shows it.
pub(crate) fn rekey(from: TabKey, to: TabKey) {
    let moved = PAGES.with(|p| p.borrow_mut().remove(&from));
    if let Some(mut page) = moved {
        page.preview_host = None;
        // Whatever `to` had goes outside the borrow, as in `remove`.
        let _old = PAGES.with(|p| p.borrow_mut().insert(to, page));
    }
}

/// Forgets `key`'s page. The record is the caller's to drop: outside the borrow.
pub(crate) fn remove(key: TabKey) -> Option<Page> {
    PAGES.with(|p| p.borrow_mut().remove(&key))
}
