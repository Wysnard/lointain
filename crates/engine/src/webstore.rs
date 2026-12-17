//! The Chrome Web Store's install button says "Add to Lointain" here, not "Add to Chrome".
//!
//! The store is ordinary web content: the button is a DOM element Google draws. When a page of
//! the store finishes loading, [`script_for`] gives the script (`webstore.js`) that relabels the
//! button and its states ("Added to Chrome", "Remove from Chrome") and keeps doing so as the
//! single-page app redraws. It changes words only: the install is Chromium's own flow with its own
//! consent dialog, and what follows is `is_extension_package` and the app's extension watcher.
//! Always on: there is nothing to configure, so no setting, bar command or CLI flag.
//!
//! It runs in every Space, because it hangs on the page's load, not on a cookie jar. The hidden
//! trace check (`tests/traces/webstore-label.jsonl`) also lets `http://127.0.0.1:47183/webstore.html`,
//! a fixture that draws the store's button states, stand in for the store.

/// The relabelling script.
const SCRIPT: &str = include_str!("webstore.js");

/// The fixture the hidden trace check loads in place of the store (see the module note).
const FIXTURE: &str = "http://127.0.0.1:47183/webstore.html";

/// The script to run in the main frame of `url`, once it has loaded, or `None` for any other page.
/// `hidden`: the process is the trace check, which also accepts the fixture.
pub(crate) fn script_for(url: &str, hidden: bool) -> Option<&'static str> {
    (is_web_store(url) || (hidden && url.split(['?', '#']).next() == Some(FIXTURE))).then_some(SCRIPT)
}

/// Whether `url` is a page of the Chrome Web Store: https, the store's own host (not a name that
/// merely starts with it), or the old address `chrome.google.com/webstore`.
fn is_web_store(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let (authority, path) = rest.split_once(['/', '?', '#']).map_or((rest, ""), |(a, _)| (a, &rest[a.len()..]));
    let path = path.split(['?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = host.strip_suffix(":443").unwrap_or(host).to_ascii_lowercase();
    host == "chromewebstore.google.com" || (host == "chrome.google.com" && (path == "/webstore" || path.starts_with("/webstore/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_store_gets_the_script() {
        for url in [
            "https://chromewebstore.google.com/",
            "https://chromewebstore.google.com/detail/ublock-origin/cjpalhdlnbpafiamejdnhcphjbkeiagm",
            "https://chromewebstore.google.com/category/extensions?hl=en",
            "https://ChromeWebStore.google.com:443/search/dark",
            "https://chrome.google.com/webstore/detail/x/abc",
            "https://chrome.google.com/webstore",
        ] {
            assert!(script_for(url, false).is_some(), "{url}");
        }
    }

    #[test]
    fn no_other_page_does() {
        for url in [
            "http://chromewebstore.google.com/",
            "https://chromewebstore.google.com.evil.example/",
            "https://evil.example/chromewebstore.google.com/",
            "https://evil.example/?u=https://chromewebstore.google.com/",
            "https://chromewebstore.google.com@evil.example/",
            "https://notchromewebstore.google.com/",
            "https://chrome.google.com/",
            "https://chrome.google.com/webstorefront",
            "https://www.google.com/",
            "https://addons.mozilla.org/",
            "lointain://settings",
            "",
        ] {
            assert!(script_for(url, false).is_none(), "{url}");
            assert!(script_for(url, true).is_none(), "{url}");
        }
    }

    #[test]
    fn only_the_hidden_check_takes_the_fixture() {
        let url = "http://127.0.0.1:47183/webstore.html";
        assert!(script_for(url, false).is_none());
        assert!(script_for(url, true).is_some());
        assert!(script_for("http://127.0.0.1:47183/home.html", true).is_none());
    }

    #[test]
    fn the_script_names_every_state_and_changes_only_buttons() {
        for word in ["Add to", "Added to", "Remove from", "Lointain", "closest(BUTTON)", "shadowRoot", "MutationObserver"] {
            assert!(SCRIPT.contains(word), "{word}");
        }
        assert!(!SCRIPT.contains("style"), "words only: no restyling");
    }
}
