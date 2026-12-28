//! What a page shows until its site arrives. The ground behind a page is white, as the web expects:
//! one that sets no background is black text on it. In a dark window that glares while a slow site
//! answers, so there it is the grey of the card behind the page until the site is there.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Mutex;

use cef::{Browser, BrowserView, ImplView, browser_view_get_for_browser};

use crate::TabKey;

const WHITE: u32 = 0xFF_FF_FF_FF;

/// The colour to wait on, or `None` for white.
static COLOUR: Mutex<Option<[u8; 3]>> = Mutex::new(None);

thread_local! {
    /// The pages whose site has not arrived.
    static WAITING: RefCell<HashSet<TabKey>> = RefCell::new(HashSet::new());
}

/// For pages made from now on.
pub fn set_loading_colour(colour: Option<[u8; 3]>) {
    *COLOUR.lock().unwrap() = colour;
}

/// The ground of `key` as it is now, for Chromium to be given again when it changes it by itself.
pub(crate) fn ground(key: TabKey) -> u32 {
    let waits = WAITING.with(|w| w.borrow().contains(&key));
    match *COLOUR.lock().unwrap() {
        Some([r, g, b]) if waits => 0xFF << 24 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b),
        _ => WHITE,
    }
}

/// The page `key` was just made: nothing of its site is there yet.
pub(crate) fn begin(key: TabKey, view: &BrowserView) {
    WAITING.with(|w| w.borrow_mut().insert(key));
    let ground = ground(key);
    if ground != WHITE {
        view.set_background_color(ground);
    }
}

/// The site of `key` is here, at `url`.
pub(crate) fn arrived(key: TabKey, url: &str, browser: &mut Browser) {
    if url.is_empty() || url == "about:blank" {
        return;
    }
    let was = ground(key);
    if WAITING.with(|w| w.borrow_mut().remove(&key))
        && was != WHITE
        && let Some(view) = browser_view_get_for_browser(Some(browser))
    {
        view.set_background_color(WHITE);
    }
}

pub(crate) fn closed(key: TabKey) {
    WAITING.with(|w| w.borrow_mut().remove(&key));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_waits_on_the_colour_only_until_its_site_is_there() {
        assert_eq!(ground(7), WHITE);
        WAITING.with(|w| w.borrow_mut().insert(7));
        assert_eq!(ground(7), WHITE, "in the light");
        set_loading_colour(Some([0x2E, 0x2E, 0x31]));
        assert_eq!((ground(7), ground(8)), (0xFF_2E_2E_31, WHITE), "only the page that waits");
        closed(7);
        assert_eq!(ground(7), WHITE);
        set_loading_colour(None);
    }
}
