//! Deleting Chromium's own copy of the history, as data.
//!
//! Chromium keeps every page visited in each profile's `History` file, beside Lointain's own list.
//! CEF has no call to delete from it; the documented way in is Chrome's extension API
//! (`chrome.history.deleteUrl`, `deleteRange`), which also takes the pages' favicon and top-site
//! rows and touches no cookies, logins or site storage. Lointain ships a tiny extension that holds
//! only that permission ([`MANIFEST`]; no background, so it costs no process) and runs [`script`]
//! on its page, in each profile in turn: see `history_sweep.rs` in the app.

use serde::{Deserialize, Serialize};

use crate::history::{ClearRange, LocalDate, LocalStamp, in_clear_range};
use crate::url;

/// Fixes the extension's id wherever its folder is (Chromium hashes the key into the id).
const KEY: &str = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAphSinmxNIWZRIvoNLM8M+n0pLGhFGeZ4N53EKDxV0IFSzqObNfTiud/pIn1PsaC32bRMe5W+f/Pb/diQuBSMEbjn6wjNXUL1Gi3RQIbdx3akyvSAsohlvXvuJM47yJZ+U7Kj6ndyrxJB4y5E6mjVJE7xn3xDV+NvFNwYFMkS9Dvm2ucgunkoRa5A+XEDKKIR9/Cl5w07kOhu2j8rTSv0+ZjqSN7uHyfG1+d5qNFobNlXhyqLtMFsYKtRUozfYCwXN8ag7985F3c/iTQfq81emS0KXVIYhvdc6/s8aG5Egh7V8QsaE7lRzL8Sl9mKjesqwmFAG88Y7QXvhtuf4EwBdwIDAQAB";

/// The extension's id. Every list of extensions leaves it out: it is part of Lointain.
pub const EXTENSION_ID: &str = "ddajlknhbegbpnlglnhiclhgchlnobap";

/// The page [`script`] runs on.
pub const PAGE_URL: &str = "chrome-extension://ddajlknhbegbpnlglnhiclhgchlnobap/page.html";

/// The extension's files: name and contents.
pub fn extension_files() -> [(&'static str, String); 2] {
    let manifest = serde_json::json!({
        "manifest_version": 3,
        "name": "Lointain History",
        "description": "Part of Lointain: clears Chromium's copy of the history you clear.",
        "version": "1",
        "key": KEY,
        "permissions": ["history"],
    });
    [("manifest.json", format!("{manifest:#}")), ("page.html", "<!doctype html><title>Lointain</title>".into())]
}

/// One removal from the History tab, to repeat in Chromium's copy.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sweep {
    /// Pages that go altogether, whenever they were visited.
    pub urls: Vec<String>,
    /// Every visit from the first second up to (not including) the second, in Unix seconds: also
    /// what Lointain's list never showed (redirects, pages beyond its cap).
    pub range: Option<(u64, u64)>,
}

impl Sweep {
    /// Removing single pages.
    pub fn pages(urls: &[String]) -> Sweep {
        Sweep { urls: urls.iter().flat_map(|u| forms(u)).collect(), range: None }
    }

    /// Clearing `range`, which removed `urls` from Lointain's list. Clearing everything needs no
    /// address, so none is written down.
    pub fn cleared(range: ClearRange, urls: &[String], now: u64, today: LocalDate, resolve_ts: impl Fn(u64) -> Option<LocalStamp>) -> Sweep {
        let start = range_start(range, now, today, resolve_ts);
        let pages = if range == ClearRange::All { Sweep::default() } else { Sweep::pages(urls) };
        Sweep { range: Some((start, now + 1)), ..pages }
    }
}

/// The addresses Chromium may hold a page under: as Lointain shows it, as Lointain asked for it
/// (a PDF's hidden side panel), and the `http` one Chromium upgraded.
fn forms(u: &str) -> Vec<String> {
    let mut out = vec![u.to_string()];
    let pdf = url::with_pdf_navpanes_hidden(u);
    if pdf != u {
        out.push(pdf);
    }
    if let Some(rest) = u.strip_prefix("https://") {
        out.push(format!("http://{rest}"));
    }
    out
}

/// The first second of `range`, by the very rule that picks the pages it clears.
fn range_start(range: ClearRange, now: u64, today: LocalDate, resolve_ts: impl Fn(u64) -> Option<LocalStamp>) -> u64 {
    if range == ClearRange::All {
        return 0;
    }
    // Inside at `now`, outside nine days ago, and it changes once between: halve down to it.
    let (mut outside, mut inside) = (now.saturating_sub(9 * 86_400), now);
    while inside - outside > 1 {
        let mid = outside + (inside - outside) / 2;
        if in_clear_range(mid, range, now, today, &resolve_ts) { inside = mid } else { outside = mid }
    }
    inside
}

/// What the DevTools call [`script`] makes answers when Chromium did all of it.
const DONE: &str = "swept";

/// `Runtime.evaluate`'s parameters for `sweeps`, on [`PAGE_URL`]. Chromium writes each deletion to
/// disk as it makes it; the last call answers after all of them. The page's own visit goes too.
pub fn eval_params(sweeps: &[Sweep]) -> String {
    let list = serde_json::to_string(sweeps).unwrap_or_else(|_| "[]".into());
    let script = format!(
        "(async () => {{ const h = chrome.history; for (const s of {list}) {{ \
         for (const url of s.urls) if (URL.canParse(url)) await h.deleteUrl({{url}}); \
         if (s.range) await h.deleteRange({{startTime: s.range[0] * 1000, endTime: s.range[1] * 1000}}); }} \
         await h.deleteUrl({{url: location.href}}); await h.search({{text: '', maxResults: 1}}); return '{DONE}'; }})()"
    );
    serde_json::json!({ "expression": script, "returnByValue": true, "awaitPromise": true }).to_string()
}

/// Whether the call's answer (`CdpResult`) says Chromium did it all.
pub fn done(ok: bool, result: &str) -> bool {
    ok && serde_json::from_str::<serde_json::Value>(result).is_ok_and(|v| v["result"]["value"] == DONE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3600;
    /// 2026-12-13 15:00 in a zone an hour ahead of UTC.
    const NOW: u64 = 1_797_170_400;

    fn stamp(ts: u64) -> Option<LocalStamp> {
        LocalStamp::from_epoch_offset(ts, HOUR as i64)
    }

    #[test]
    fn a_cleared_range_starts_where_the_dialog_starts_counting() {
        let today = stamp(NOW).unwrap().date;
        let midnight = NOW - stamp(NOW).unwrap().hour as u64 * HOUR - stamp(NOW).unwrap().minute as u64 * 60;
        let urls = vec!["https://a.example/".to_string()];
        let start = |r| Sweep::cleared(r, &urls, NOW, today, stamp).range;
        assert_eq!(start(ClearRange::LastHour), Some((NOW - HOUR, NOW + 1)));
        assert_eq!(start(ClearRange::Today), Some((midnight, NOW + 1)));
        assert_eq!(start(ClearRange::Last7Days), Some((midnight - 6 * 24 * HOUR, NOW + 1)));
        assert_eq!(start(ClearRange::All), Some((0, NOW + 1)));
        assert!(Sweep::cleared(ClearRange::All, &urls, NOW, today, stamp).urls.is_empty(), "no address is written down");
        assert!(!Sweep::cleared(ClearRange::Today, &urls, NOW, today, stamp).urls.is_empty(), "a page also visited earlier goes whole");
    }

    #[test]
    fn a_page_goes_under_every_address_chromium_has_it_by() {
        assert_eq!(
            Sweep::pages(&["https://a.example/x.pdf".into()]).urls,
            ["https://a.example/x.pdf", "https://a.example/x.pdf#navpanes=0", "http://a.example/x.pdf"]
        );
        assert_eq!(Sweep::pages(&["http://a.example/".into()]).urls, ["http://a.example/"]);
    }

    #[test]
    fn only_chromiums_own_yes_counts_as_done() {
        assert!(done(true, r#"{"result":{"type":"string","value":"swept"}}"#));
        assert!(!done(false, r#"{"result":{"type":"string","value":"swept"}}"#));
        assert!(!done(true, r#"{"result":{"type":"object"},"exceptionDetails":{"text":"Uncaught"}}"#));
        assert!(!done(true, "not json"));
    }

    #[test]
    fn an_address_cannot_break_out_of_the_script() {
        let nasty = r#"https://a.example/"});alert(1);//"#.to_string();
        let v: serde_json::Value = serde_json::from_str(&eval_params(&[Sweep::pages(std::slice::from_ref(&nasty))])).unwrap();
        assert!(v["expression"].as_str().unwrap().contains(&serde_json::to_string(&nasty).unwrap()), "it stays one quoted string");
    }
}
