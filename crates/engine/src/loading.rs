//! What a page shows until its site has drawn something. The ground behind a page is white, as the web
//! expects: one that sets no background is black text on it. In a dark window that glares while a slow
//! site answers and while a dark one gets ready to draw, so there it is the grey of the card behind the
//! page until the site's first paint.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;

use cef::{Browser, BrowserHost, BrowserView, ImplBrowser, ImplBrowserHost, ImplView, browser_view_get_for_browser};

use crate::TabKey;
use crate::site_cdp::{PENDING_SITE_CDP, SiteCdpOp, next_site_cdp_id};

const WHITE: u32 = 0xFF_FF_FF_FF;

/// The colour to wait on, or `None` for white.
static COLOUR: Mutex<Option<[u8; 3]>> = Mutex::new(None);

thread_local! {
    /// The pages whose site has not drawn yet, and whether it has begun to arrive.
    static WAITING: RefCell<HashMap<TabKey, bool>> = RefCell::new(HashMap::new());
}

/// For pages made from now on.
pub fn set_loading_colour(colour: Option<[u8; 3]>) {
    *COLOUR.lock().unwrap() = colour;
}

/// The ground of `key` as it is now, for Chromium to be given again when it changes it by itself.
pub(crate) fn ground(key: TabKey) -> u32 {
    let waits = WAITING.with(|w| w.borrow().contains_key(&key));
    match *COLOUR.lock().unwrap() {
        Some([r, g, b]) if waits => 0xFF << 24 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b),
        _ => WHITE,
    }
}

/// The page `key` was just made: nothing of its site is there yet.
pub(crate) fn begin(key: TabKey, view: &BrowserView) {
    WAITING.with(|w| w.borrow_mut().insert(key, false));
    let ground = ground(key);
    if ground != WHITE {
        view.set_background_color(ground);
    }
}

/// Asks Chromium to say when the page first paints, in a dark window only: nothing waits in a light one.
pub(crate) fn watch(host: &BrowserHost) {
    if COLOUR.lock().unwrap().is_some() {
        send(host, "Page.enable", serde_json::json!({}));
        send(host, "Page.setLifecycleEventsEnabled", serde_json::json!({ "enabled": true }));
    }
}

fn send(host: &BrowserHost, method: &str, params: serde_json::Value) {
    let id = next_site_cdp_id();
    PENDING_SITE_CDP.lock().unwrap().insert(id, SiteCdpOp::FirstPaint);
    let msg = serde_json::json!({ "id": id, "method": method, "params": params }).to_string();
    if host.send_dev_tools_message(Some(msg.as_bytes())) == 0 {
        PENDING_SITE_CDP.lock().unwrap().remove(&id);
    }
}

/// The site of `key` answered, at `url`. The empty page every tab starts on is not a site.
pub(crate) fn arrived(key: TabKey, url: &str) {
    if !url.is_empty() && url != "about:blank" {
        WAITING.with(|w| {
            if let Some(here) = w.borrow_mut().get_mut(&key) {
                *here = true;
            }
        });
    }
}

/// Whether a DevTools event says that a page painted for the first time.
pub(crate) fn is_first_paint(method: &str, params: &[u8]) -> bool {
    method == "Page.lifecycleEvent" && serde_json::from_slice::<serde_json::Value>(params).is_ok_and(|v| v["name"] == "firstPaint")
}

/// The page `key` painted, or its load ended with nothing to paint: if its site is there, its ground is
/// white from now on, as the web expects.
pub(crate) fn painted(key: TabKey, browser: &mut Browser) {
    let was = ground(key);
    if !settle(key) {
        return;
    }
    if was != WHITE
        && let Some(view) = browser_view_get_for_browser(Some(browser))
    {
        view.set_background_color(WHITE);
    }
    if was != WHITE
        && let Some(host) = browser.host()
    {
        send(&host, "Page.disable", serde_json::json!({}));
    }
}

/// Stops waiting for a site that has arrived; true when it was waited for.
fn settle(key: TabKey) -> bool {
    WAITING.with(|w| {
        let mut w = w.borrow_mut();
        w.get(&key) == Some(&true) && w.remove(&key).is_some()
    })
}

/// The page `from` now goes by `to` (a preview that is kept).
pub(crate) fn rekey(from: TabKey, to: TabKey) {
    WAITING.with(|w| {
        let mut w = w.borrow_mut();
        if let Some(here) = w.remove(&from) {
            w.insert(to, here);
        }
    });
}

pub(crate) fn closed(key: TabKey) {
    WAITING.with(|w| w.borrow_mut().remove(&key));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_waits_on_the_colour_until_its_site_has_painted() {
        const GREY: u32 = 0xFF_25_25_28;
        assert_eq!(ground(7), WHITE);
        WAITING.with(|w| w.borrow_mut().insert(7, false));
        assert_eq!(ground(7), WHITE, "in the light");
        set_loading_colour(Some([0x25, 0x25, 0x28]));
        assert_eq!((ground(7), ground(8)), (GREY, WHITE), "only the page that waits");
        arrived(7, "about:blank");
        assert!(!settle(7) && ground(7) == GREY, "the empty page it starts on paints too");
        arrived(7, "https://dark.example/");
        assert_eq!(ground(7), GREY, "it answered, and has drawn nothing yet");
        rekey(7, 9);
        assert_eq!((ground(7), ground(9)), (WHITE, GREY));
        assert!(settle(9) && ground(9) == WHITE && !settle(9));
        arrived(9, "https://dark.example/next");
        assert_eq!(ground(9), WHITE, "its next page is drawn over this one");
        set_loading_colour(None);
    }

    #[test]
    fn a_first_paint_is_told_from_the_rest() {
        let at = |name: &str| format!(r#"{{"frameId":"F","loaderId":"L","name":"{name}","timestamp":1.5}}"#);
        assert!(is_first_paint("Page.lifecycleEvent", at("firstPaint").as_bytes()));
        assert!(!is_first_paint("Page.lifecycleEvent", at("commit").as_bytes()));
        assert!(!is_first_paint("Page.loadEventFired", at("firstPaint").as_bytes()));
        assert!(!is_first_paint("Page.lifecycleEvent", b"{"));
    }
}
