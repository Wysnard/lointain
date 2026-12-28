//! What a page shows until its site arrives. Chromium's own is white, which glares in a dark
//! window while a slow site answers. In the dark it is the grey of the card behind the page, and
//! white again once the site is there: a page that sets no background is black text on it.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Mutex;

use cef::{BrowserHost, ImplBrowserHost};

use crate::TabKey;
use crate::site_cdp::{PENDING_SITE_CDP, SiteCdpOp, next_site_cdp_id};

/// The colour to wait on, or `None` for Chromium's white.
static COLOUR: Mutex<Option<[u8; 3]>> = Mutex::new(None);

thread_local! {
    /// The pages that wait on it.
    static WAITING: RefCell<HashSet<TabKey>> = RefCell::new(HashSet::new());
}

/// For pages made from now on.
pub fn set_loading_colour(colour: Option<[u8; 3]>) {
    *COLOUR.lock().unwrap() = colour;
}

/// The page `key` was just made: nothing of its site is there yet.
pub(crate) fn begin(key: TabKey, host: &BrowserHost) {
    let Some([r, g, b]) = *COLOUR.lock().unwrap() else { return };
    if send(host, serde_json::json!({ "color": { "r": r, "g": g, "b": b, "a": 1 } })) {
        WAITING.with(|w| w.borrow_mut().insert(key));
    }
}

/// The site of `key` is here, at `url`.
pub(crate) fn arrived(key: TabKey, url: &str, host: &BrowserHost) {
    if url.is_empty() || url == "about:blank" {
        return;
    }
    if WAITING.with(|w| w.borrow_mut().remove(&key)) {
        send(host, serde_json::json!({}));
    }
}

pub(crate) fn closed(key: TabKey) {
    WAITING.with(|w| w.borrow_mut().remove(&key));
}

fn send(host: &BrowserHost, params: serde_json::Value) -> bool {
    let id = next_site_cdp_id();
    // Its answer is nothing to anyone.
    PENDING_SITE_CDP.lock().unwrap().insert(id, SiteCdpOp::Background);
    let msg = serde_json::json!({ "id": id, "method": "Emulation.setDefaultBackgroundColorOverride", "params": params }).to_string();
    let sent = host.send_dev_tools_message(Some(msg.as_bytes())) != 0;
    if !sent {
        PENDING_SITE_CDP.lock().unwrap().remove(&id);
    }
    sent
}
