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

#[derive(Clone, Debug, Default)]
struct WaitingPage {
    arrived: bool,
    colored: bool,
    /// DevTools `frameId` of the main frame, learned from `Page.frameNavigated` (where `parentId`
    /// is absent). Matching DevTools `frameId` against DevTools `frameId` avoids comparing against
    /// CEF's incompatible `Frame::identifier()` format.
    main_frame: Option<String>,
}

thread_local! {
    /// The pages whose site has not drawn yet.
    static WAITING: RefCell<HashMap<TabKey, WaitingPage>> = RefCell::new(HashMap::new());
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
    let colored = COLOUR.lock().unwrap().is_some();
    WAITING.with(|w| w.borrow_mut().insert(key, WaitingPage { arrived: false, colored, main_frame: None }));
    let ground = ground(key);
    if ground != WHITE {
        view.set_background_color(ground);
    }
}

/// Asks Chromium to say when the page first paints, in a dark window only: nothing waits in a light one.
pub(crate) fn watch(key: TabKey, host: &BrowserHost) {
    if COLOUR.lock().unwrap().is_some() {
        send(key, host, "Page.enable", serde_json::json!({}));
        send(key, host, "Page.setLifecycleEventsEnabled", serde_json::json!({ "enabled": true }));
    }
}

fn send(key: TabKey, host: &BrowserHost, method: &str, params: serde_json::Value) {
    let id = next_site_cdp_id();
    PENDING_SITE_CDP.lock().unwrap().insert(id, SiteCdpOp::FirstPaint { tab: key });
    let msg = serde_json::json!({ "id": id, "method": method, "params": params }).to_string();
    if host.send_dev_tools_message(Some(msg.as_bytes())) == 0 {
        PENDING_SITE_CDP.lock().unwrap().remove(&id);
    }
}

/// The site of `key` answered, at `url`. The empty page every tab starts on is not a site.
pub(crate) fn arrived(key: TabKey, url: &str) {
    if !url.is_empty() && url != "about:blank" {
        WAITING.with(|w| {
            if let Some(p) = w.borrow_mut().get_mut(&key) {
                p.arrived = true;
            }
        });
    }
}

/// Processes a DevTools `Page.*` event for `key`, recording the DevTools main-frame id from
/// `Page.frameNavigated` and returning `true` when the main frame reports `firstPaint`.
pub(crate) fn on_dev_tools_event(key: TabKey, method: &str, params: &[u8]) -> bool {
    if method == "Page.frameNavigated" {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(params)
            && v["frame"].get("parentId").is_none_or(|p| p.is_null())
            && let Some(id) = v["frame"]["id"].as_str()
        {
            WAITING.with(|w| {
                if let Some(p) = w.borrow_mut().get_mut(&key) {
                    p.main_frame = Some(id.to_string());
                }
            });
        }
        return false;
    }
    let main_id = WAITING.with(|w| w.borrow().get(&key).and_then(|p| p.main_frame.clone()));
    is_first_paint(method, params, main_id.as_deref())
}

/// Whether a DevTools event says that the main frame painted for the first time.
pub(crate) fn is_first_paint(method: &str, params: &[u8], main_frame_id: Option<&str>) -> bool {
    if method != "Page.lifecycleEvent" {
        return false;
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(params) else { return false };
    if v["name"] != "firstPaint" {
        return false;
    }
    match (main_frame_id, v["frameId"].as_str()) {
        (Some(main), Some(frame)) => frame == main,
        _ => true,
    }
}

/// Whether a settled page needs its Chromium background reset to white (either it is still
/// colored, or it started dark before the window switched to light mode).
fn should_reset(was: u32, was_colored: bool) -> bool {
    was != WHITE || was_colored
}

/// The page `key` painted, or its load ended with nothing to paint: if its site is there, its ground is
/// white from now on, as the web expects (even if the window switched to light mode meanwhile).
pub(crate) fn painted(key: TabKey, browser: &mut Browser, reason: &str) {
    let was = ground(key);
    let Some(was_colored) = settle(key) else {
        return;
    };
    let reset = should_reset(was, was_colored);
    if reset && crate::handlers::debug() {
        eprintln!("[loading] reset tab={key} reason={reason}");
    }
    if reset
        && let Some(view) = browser_view_get_for_browser(Some(browser))
    {
        view.set_background_color(WHITE);
    }
    if reset
        && let Some(host) = browser.host()
    {
        send(key, &host, "Page.disable", serde_json::json!({}));
    }
}

/// Stops waiting for a site that has arrived; returns `Some(was_colored)` when it was waited for.
fn settle(key: TabKey) -> Option<bool> {
    WAITING.with(|w| {
        let mut w = w.borrow_mut();
        if w.get(&key).is_some_and(|p| p.arrived) {
            w.remove(&key).map(|p| p.colored)
        } else {
            None
        }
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
        WAITING.with(|w| w.borrow_mut().insert(7, WaitingPage { arrived: false, colored: true, main_frame: None }));
        assert_eq!(ground(7), WHITE, "in the light");
        set_loading_colour(Some([0x25, 0x25, 0x28]));
        assert_eq!((ground(7), ground(8)), (GREY, WHITE), "only the page that waits");
        arrived(7, "about:blank");
        assert!(settle(7).is_none() && ground(7) == GREY, "the empty page it starts on paints too");
        arrived(7, "https://dark.example/");
        assert_eq!(ground(7), GREY, "it answered, and has drawn nothing yet");
        rekey(7, 9);
        assert_eq!((ground(7), ground(9)), (WHITE, GREY));
        // Even if the app switches back to light mode before first paint, `settle` remembers it was colored
        // and `should_reset` still resets Chromium's background back to WHITE.
        set_loading_colour(None);
        let was = ground(9);
        let was_colored = settle(9).expect("settled after light-mode switch");
        assert!(was_colored);
        assert!(should_reset(was, was_colored), "switched-to-light page must still reset to WHITE");
        assert!(!should_reset(WHITE, false), "uncolored light page needs no reset");
        assert!(ground(9) == WHITE && settle(9).is_none());
        arrived(9, "https://dark.example/next");
        assert_eq!(ground(9), WHITE, "its next page is drawn over this one");
    }

    #[test]
    fn a_first_paint_is_told_from_the_rest() {
        let at = |name: &str| format!(r#"{{"frameId":"F","loaderId":"L","name":"{name}","timestamp":1.5}}"#);
        assert!(is_first_paint("Page.lifecycleEvent", at("firstPaint").as_bytes(), Some("F")));
        assert!(!is_first_paint("Page.lifecycleEvent", at("firstPaint").as_bytes(), Some("OTHER")), "subframe paint ignored");
        assert!(!is_first_paint("Page.lifecycleEvent", at("commit").as_bytes(), Some("F")));
        assert!(!is_first_paint("Page.loadEventFired", at("firstPaint").as_bytes(), Some("F")));
        assert!(!is_first_paint("Page.lifecycleEvent", b"{", None));

        // DevTools Page.frameNavigated learns the real DevTools main-frame id (ignoring subframes
        // that carry parentId), then filters firstPaint using that exact DevTools id.
        WAITING.with(|w| w.borrow_mut().insert(42, WaitingPage { arrived: true, colored: true, main_frame: None }));
        assert!(!on_dev_tools_event(42, "Page.frameNavigated", br#"{"frame":{"id":"DEVTOOLS_MAIN_HEX","url":"https://example.com"}}"#));
        assert!(!on_dev_tools_event(42, "Page.frameNavigated", br#"{"frame":{"id":"SUBFRAME_HEX","parentId":"DEVTOOLS_MAIN_HEX","url":"https://ads.example"}}"#));
        assert!(!on_dev_tools_event(42, "Page.lifecycleEvent", br#"{"frameId":"SUBFRAME_HEX","name":"firstPaint"}"#), "subframe paint ignored");
        assert!(on_dev_tools_event(42, "Page.lifecycleEvent", br#"{"frameId":"DEVTOOLS_MAIN_HEX","name":"firstPaint"}"#), "main-frame paint accepted");
        closed(42);
        assert!(!WAITING.with(|w| w.borrow().contains_key(&42)), "closed() removes the page from WAITING");
        assert_eq!(ground(42), WHITE, "closed page returns WHITE ground");
    }
}
