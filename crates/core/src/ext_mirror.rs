//! The first Space's Web Store extensions in every other Space, as data.
//!
//! Each Space is a Chromium profile of its own, and an extension from the Web Store is installed in
//! one profile. A file named after the extension in the profile folder's `External Extensions`
//! ([`FILE`]) has Chromium install it from the store in the others too, and keep it up to date.
//! It arrives switched off and allowed on every site, so [`eval_params`] then gives it the site
//! access and the switch it has in the first Space, in that order: an extension kept to a few sites
//! never runs on the rest. The files and the hidden page: `ext_mirror.rs` in the app.

use serde::{Deserialize, Serialize};

use crate::ext_manage::HostAccess;

/// What each file says: get it from the Web Store.
pub const FILE: &str = r#"{"external_update_url":"https://clients2.google.com/service/update2/crx"}"#;

/// An extension of the first Space, as the others are to have it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Mirrored {
    pub id: String,
    pub on: bool,
    /// Where it may run, in Chromium's words ([`HostAccess::chromium`]).
    pub access: &'static str,
    /// The sites allowed one by one.
    pub sites: Vec<String>,
}

impl Mirrored {
    /// `withheld`: the person limited its sites, to `sites`.
    pub fn new(id: String, on: bool, withheld: bool, sites: Vec<String>) -> Mirrored {
        let access = match (withheld, sites.is_empty()) {
            (false, _) => HostAccess::OnAllSites,
            (true, true) => HostAccess::OnClick,
            (true, false) => HostAccess::OnSpecificSites,
        };
        Mirrored { id, on, access: access.chromium(), sites: if withheld { sites } else { vec![] } }
    }
}

/// What Chromium has in a profile once the script ran.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Answer {
    /// Switched on.
    pub running: Vec<String>,
    /// Not installed yet: it was added after the profile opened, or there is no network.
    pub missing: Vec<String>,
    /// What Chromium refused.
    pub errors: Vec<String>,
}

/// `Runtime.evaluate`'s parameters for Chromium's extension manager page in one profile: waits a
/// moment for what Chromium is still installing, then makes it all as `want` says. One whose
/// sites could not be limited is left off, and one from a file the first Space no longer has is
/// switched off (Chromium removes it at the next start).
pub fn eval_params(want: &[Mirrored]) -> String {
    let want = serde_json::to_string(want).unwrap_or_else(|_| "[]".into());
    let script = format!(
        "(async () => {{ const dp = chrome.developerPrivate, mg = chrome.management, want = {want}, errors = []; \
         const all = () => dp.getExtensionsInfo({{includeDisabled: true, includeTerminated: true}}); \
         const missing = (items) => want.filter((w) => !items.some((i) => i.id === w.id)).map((w) => w.id); \
         let items = await all(); \
         for (let n = 0; n < 30 && missing(items).length; n++) {{ await new Promise((r) => setTimeout(r, 500)); items = await all(); }} \
         for (const i of items) {{ \
         const w = want.find((w) => w.id === i.id), on = i.state === 'ENABLED'; \
         try {{ \
         if (!w) {{ if (on && i.location === 'THIRD_PARTY') await mg.setEnabled(i.id, false); continue; }} \
         if (on && !w.on) await mg.setEnabled(i.id, false); \
         const rh = i.permissions && i.permissions.runtimeHostPermissions; \
         if (rh) {{ \
         if (rh.hostAccess !== w.access) await dp.updateExtensionConfiguration({{extensionId: i.id, hostAccess: w.access}}); \
         if (w.access === 'ON_SPECIFIC_SITES') {{ \
         const had = rh.hostAccess === w.access ? rh.hosts.filter((h) => h.granted).map((h) => h.host) : []; \
         for (const h of had) if (!w.sites.includes(h)) await dp.removeHostPermission(i.id, h); \
         for (const h of w.sites) if (!had.includes(h)) await dp.addHostPermission(i.id, h); }} }} \
         if (w.on && !on) await mg.setEnabled(i.id, true); \
         }} catch (e) {{ errors.push(i.name + ': ' + ((e && e.message) || e)); }} }} \
         items = await all(); \
         return JSON.stringify({{running: items.filter((i) => i.state === 'ENABLED').map((i) => i.id), missing: missing(items), errors}}); }})()"
    );
    serde_json::json!({ "expression": script, "returnByValue": true, "awaitPromise": true }).to_string()
}

/// The call's answer (`CdpResult`), or what went wrong.
pub fn answer(ok: bool, result: &str) -> Result<Answer, String> {
    let said = || result.chars().take(300).collect::<String>();
    let v: serde_json::Value = serde_json::from_str(result).map_err(|_| said())?;
    let text = v["result"]["value"].as_str().filter(|_| ok).ok_or_else(said)?;
    serde_json::from_str(text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limited_sites_stay_limited() {
        let sites = || vec!["https://bank.example/*".to_string()];
        let m = |withheld, sites| Mirrored::new("a".into(), true, withheld, sites);
        assert_eq!((m(true, sites()).access, m(true, sites()).sites), ("ON_SPECIFIC_SITES", sites()));
        assert_eq!(m(true, vec![]).access, "ON_CLICK");
        assert_eq!((m(false, sites()).access, m(false, sites()).sites), ("ON_ALL_SITES", vec![]));
        // The switch comes after the sites, so nothing runs wider in between.
        let script = eval_params(&[m(true, sites())]);
        let at = |s: &str| script.find(s).unwrap_or_else(|| panic!("{s}"));
        assert!(at("updateExtensionConfiguration") < at("addHostPermission") && at("addHostPermission") < at("setEnabled(i.id, true)"));
    }

    #[test]
    fn an_answer_is_read_and_a_failure_says_why() {
        let ok = r#"{"result":{"type":"string","value":"{\"running\":[\"a\"],\"missing\":[\"b\"],\"errors\":[]}"}}"#;
        assert_eq!(answer(true, ok).unwrap(), Answer { running: vec!["a".into()], missing: vec!["b".into()], errors: vec![] });
        assert!(answer(false, ok).is_err());
        assert!(answer(true, r#"{"exceptionDetails":{"text":"no dp"}}"#).unwrap_err().contains("no dp"));
    }
}
