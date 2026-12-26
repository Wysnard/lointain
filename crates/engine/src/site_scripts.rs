//! Small scripts the engine runs in a few sites' pages once they have loaded, to make the page
//! say or do what suits Lointain. The first is the Chrome Web Store's install button: it says
//! "Add to Lointain", not "Add to Chrome".
//!
//! A site script changes the page's words or a small piece of its behaviour and nothing else: no
//! restyling, no imitating the site's look, and the real action (an install and its consent dialog,
//! a sign-in) stays the site's and Chromium's own. It runs when a main frame finishes loading
//! (`on_load_end`), in whatever Space the tab is in, because it hangs on the page and not on a
//! cookie jar. Always on: a script that becomes a choice needs a setting, a bar command and a CLI
//! flag (crates/core/AGENTS.md, Settings parity), wired when it does.
//!
//! **Add one:** a file in `site_scripts/` and a row in [`SITE_SCRIPTS`] (a name, the pages it is
//! for, the file, a fixture). Its source is the body of a function that gets `watch(visit,
//! attributes)` (`site_scripts/watch.js`: it visits every text node and element, shadow roots too,
//! and again after each change, so a single-page app is covered). Match on words and roles, never
//! on class names, and make `visit` idempotent. The fixture is a page in `crates/app/tests/pages`
//! that draws the site's elements by script, and a trace with a `Cdp` `Runtime.evaluate` reads what
//! the script made of it (`tests/traces/webstore-label.jsonl`). The hidden trace check, and only
//! it, treats `http://127.0.0.1:47183/<fixture>` as the site.

/// Which pages a site script is for: an https host, and optionally a path (a prefix, on a
/// whole segment: `/webstore` matches `/webstore` and `/webstore/x`, not `/webstorefront`).
struct Pages {
    host: &'static str,
    path: Option<&'static str>,
}

/// One site script.
struct SiteScript {
    /// Names the script; a page notes under this name that it ran, so it runs once a page.
    name: &'static str,
    pages: &'static [Pages],
    /// The script's body: JavaScript that uses `watch`.
    source: &'static str,
    /// The fixture page the hidden trace check loads in place of the site.
    fixture: &'static str,
}

const SITE_SCRIPTS: &[SiteScript] = &[SiteScript {
    name: "web-store",
    pages: &[Pages { host: "chromewebstore.google.com", path: None }, Pages { host: "chrome.google.com", path: Some("/webstore") }],
    source: include_str!("site_scripts/web_store.js"),
    fixture: "webstore.html",
}];

/// `watch`, as a function expression.
const WATCH: &str = include_str!("site_scripts/watch.js");

/// Where the hidden trace check serves its fixtures (`scripts/check-traces.sh`).
const FIXTURES: &str = "http://127.0.0.1:47183/";

/// The scripts to run in the main frame of `url` once it has loaded, each as a complete program,
/// or none for any other page. `hidden`: the process is the trace check, which also takes the
/// fixtures.
pub(crate) fn scripts_for(url: &str, hidden: bool) -> Vec<String> {
    SITE_SCRIPTS.iter().filter(|s| is_for(s, url, hidden)).map(program).collect()
}

fn is_for(script: &SiteScript, url: &str, hidden: bool) -> bool {
    if hidden && url.split(['?', '#']).next().and_then(|u| u.strip_prefix(FIXTURES)) == Some(script.fixture) {
        return true;
    }
    let Some((host, path)) = https_host_and_path(url) else { return false };
    script.pages.iter().any(|p| p.host == host && p.path.is_none_or(|prefix| path == prefix || path.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/'))))
}

/// The script in a function of its own, that runs once a page, with `watch` in hand.
fn program(script: &SiteScript) -> String {
    format!("(function () {{\nvar once = \"__lointain_site_{name}\";\nif (window[once]) return;\nwindow[once] = true;\nvar watch = {WATCH};\n{source}\n}})();\n", name = script.name, source = script.source)
}

/// The host (lower case, no `:443`, no user name) and path (no query) of an https address.
fn https_host_and_path(url: &str) -> Option<(String, &str)> {
    let rest = url.strip_prefix("https://")?;
    let (authority, after) = rest.split_once(['/', '\\', '?', '#']).map_or((rest, ""), |(a, _)| (a, &rest[a.len()..]));
    let path = if after.starts_with('/') { after.split(['?', '#']).next().unwrap_or("") } else { "" };
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = host.strip_suffix(":443").unwrap_or(host).to_ascii_lowercase();
    Some((host, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(url: &str) -> bool {
        !scripts_for(url, false).is_empty()
    }

    #[test]
    fn the_store_gets_its_script() {
        for url in [
            "https://chromewebstore.google.com/",
            "https://chromewebstore.google.com/detail/ublock-origin/cjpalhdlnbpafiamejdnhcphjbkeiagm",
            "https://chromewebstore.google.com/category/extensions?hl=en",
            "https://ChromeWebStore.google.com:443/search/dark",
            "https://chrome.google.com/webstore/detail/x/abc",
            "https://chrome.google.com/webstore",
            "https://chrome.google.com/webstore?hl=en",
        ] {
            assert!(runs(url), "{url}");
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
            "https://evil.example\\@chromewebstore.google.com/",
            "https://notchromewebstore.google.com/",
            "https://chrome.google.com/",
            "https://chrome.google.com/webstorefront",
            "https://www.google.com/",
            "https://addons.mozilla.org/",
            "lointain://settings",
            "",
        ] {
            assert!(!runs(url), "{url}");
            assert!(scripts_for(url, true).is_empty(), "{url}");
        }
    }

    #[test]
    fn only_the_hidden_check_takes_a_fixture() {
        for s in SITE_SCRIPTS {
            let url = format!("{FIXTURES}{}", s.fixture);
            assert!(scripts_for(&url, false).is_empty(), "{url}");
            assert_eq!(scripts_for(&url, true).len(), 1, "{url}");
            assert_eq!(scripts_for(&format!("{url}?x=1#y"), true).len(), 1, "{url}");
        }
        assert!(scripts_for(&format!("{FIXTURES}home.html"), true).is_empty());
    }

    #[test]
    fn every_script_is_named_once_and_has_its_fixture() {
        let pages = concat!(env!("CARGO_MANIFEST_DIR"), "/../app/tests/pages/");
        for (i, s) in SITE_SCRIPTS.iter().enumerate() {
            assert!(!s.pages.is_empty() && s.source.contains("watch("), "{}", s.name);
            assert!(SITE_SCRIPTS[..i].iter().all(|o| o.name != s.name), "name used twice: {}", s.name);
            assert!(std::path::Path::new(pages).join(s.fixture).exists(), "no fixture {}", s.fixture);
        }
    }

    #[test]
    fn a_program_runs_once_a_page_and_holds_the_watcher() {
        let p = &scripts_for("https://chromewebstore.google.com/", false)[0];
        assert!(p.contains("__lointain_site_web-store") && p.contains("MutationObserver") && p.contains("Add to"));
        assert!(p.trim_start().starts_with("(function () {") && p.trim_end().ends_with("})();"));
    }

    #[test]
    fn the_store_script_changes_words_only() {
        let s = SITE_SCRIPTS[0].source;
        for word in ["Add to", "Added to", "Remove from", "Lointain", "closest(BUTTON)"] {
            assert!(s.contains(word), "{word}");
        }
        assert!(!s.contains("style") && !s.contains("innerHTML"), "words only: no restyling");
    }
}
