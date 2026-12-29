//! The first Space's Web Store extensions in every other Space, as data.
//!
//! Each Space is a Chromium profile of its own, and an extension from the Web Store is installed in
//! one profile. A file named after the extension in the profile folder's `External Extensions`
//! ([`FILE`]) has Chromium install it from the store in the others too, and keep it up to date.
//! It arrives switched off and allowed on every site, so [`eval_params`] then gives it the site
//! access and the switch it has in the first Space, in that order: an extension kept to a few sites
//! never runs on the rest. One the person had added in another Space themselves stays as they have
//! it there. The files and the hidden page: `ext_mirror.rs` in the app.

use serde::{Deserialize, Serialize};

use crate::ext_manage::{HostAccess, Snapshot};

/// What each file says: get it from the Web Store.
pub const FILE: &str = r#"{"external_update_url":"https://clients2.google.com/service/update2/crx"}"#;

/// An extension of the first Space, as the others are to have it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mirrored {
    pub id: String,
    pub on: bool,
    /// Where it may run, in Chromium's words ([`HostAccess::chromium`]).
    pub access: String,
    /// The sites allowed one by one.
    pub sites: Vec<String>,
}

impl Mirrored {
    /// `withheld`: the person limited its sites, to `sites`.
    pub fn new(id: String, on: bool, withheld: bool, mut sites: Vec<String>) -> Mirrored {
        let access = match (withheld, sites.is_empty()) {
            (false, _) => HostAccess::OnAllSites,
            (true, true) => HostAccess::OnClick,
            (true, false) => HostAccess::OnSpecificSites,
        };
        sites.sort();
        sites.dedup();
        Mirrored { id, on, access: access.chromium().into(), sites: if withheld { sites } else { vec![] } }
    }

    /// Whether it may run somewhere as `self` that it may not as `to`.
    fn wider_than(&self, to: &Mirrored) -> bool {
        let all = |m: &Mirrored| m.access == HostAccess::OnAllSites.chromium();
        self.on && (!to.on || !all(to) && (all(self) || self.sites.iter().any(|s| !to.sites.contains(s))))
    }
}

/// Whether a Space left as `had` lets an extension run where `want` does not.
pub fn wider(had: &[Mirrored], want: &[Mirrored]) -> bool {
    had.iter().any(|h| want.iter().find(|w| w.id == h.id).map_or(h.on, |w| h.wider_than(w)))
}

/// The first Space's Web Store extensions, as Chromium just said.
pub fn from_snapshot(snapshot: &Snapshot) -> Vec<Mirrored> {
    let mut out: Vec<Mirrored> = snapshot
        .items
        .iter()
        .filter(|i| i.location == "FROM_STORE")
        .map(|i| {
            let sites = i.hosts.iter().filter(|h| h.granted).map(|h| h.site.clone()).collect();
            let sites = if i.host_access == Some(HostAccess::OnSpecificSites) { sites } else { vec![] };
            Mirrored::new(i.id.clone(), i.enabled(), i.host_access.is_some_and(|a| a != HostAccess::OnAllSites), sites)
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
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

/// `Runtime.evaluate`'s parameters for Chromium's extension manager page in one profile: makes
/// what is there as `want` says, and then, with `wait`, what Chromium is still installing. One
/// whose sites could not be limited is switched off, and so is one from a file that is not in
/// `want` (Chromium removes it at the next start). Those in `own` are left alone.
pub fn eval_params(want: &[Mirrored], own: &[String], wait: bool) -> String {
    let want: Vec<&Mirrored> = want.iter().filter(|w| !own.contains(&w.id)).collect();
    let json = |v: serde_json::Value| v.to_string();
    let (want, own, tries) = (json(serde_json::json!(want)), json(serde_json::json!(own)), if wait { 16 } else { 0 });
    let script = format!(
        "(async () => {{ const dp = chrome.developerPrivate, mg = chrome.management, want = {want}, own = {own}, errors = [], seen = new Set(); \
         const all = () => dp.getExtensionsInfo({{includeDisabled: true, includeTerminated: true}}); \
         const missing = (items) => want.filter((w) => !items.some((i) => i.id === w.id)).map((w) => w.id); \
         const match = async (items) => {{ for (const i of items) {{ \
         if (own.includes(i.id) || seen.has(i.id)) continue; seen.add(i.id); \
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
         }} catch (e) {{ errors.push(i.name + ': ' + ((e && e.message) || e)); \
         if (on) await mg.setEnabled(i.id, false).catch(() => {{}}); }} }} }}; \
         let items = await all(); await match(items); \
         for (let n = 0; n < {tries} && missing(items).length; n++) {{ await new Promise((r) => setTimeout(r, 500)); items = await all(); await match(items); }} \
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
        assert_eq!((m(true, sites()).access.as_str(), m(true, sites()).sites), ("ON_SPECIFIC_SITES", sites()));
        assert_eq!(m(true, vec![]).access, "ON_CLICK");
        assert_eq!((m(false, sites()).access.as_str(), m(false, sites()).sites), ("ON_ALL_SITES", vec![]));
        // The switch comes after the sites, so nothing runs wider in between.
        let script = eval_params(&[m(true, sites())], &[], true);
        let at = |s: &str| script.find(s).unwrap_or_else(|| panic!("{s}"));
        assert!(at("updateExtensionConfiguration") < at("addHostPermission") && at("addHostPermission") < at("setEnabled(i.id, true)"));
    }

    /// Whether a page may open before the Space is made to match.
    #[test]
    fn wider_says_where_an_extension_would_run_that_it_should_not() {
        let m = |on, withheld, sites: &[&str]| vec![Mirrored::new("a".into(), on, withheld, sites.iter().map(|s| s.to_string()).collect())];
        let (all, click, one, two, off) = (m(true, false, &[]), m(true, true, &[]), m(true, true, &["x"]), m(true, true, &["y", "x"]), m(false, false, &[]));
        for (had, want) in [(&all, &one), (&all, &click), (&all, &off), (&two, &one), (&one, &click), (&one, &off), (&one, &vec![])] {
            assert!(wider(had, want), "{had:?} to {want:?}");
            assert!(!wider(want, had), "{want:?} to {had:?}");
            assert!(!wider(had, had));
        }
    }

    /// What the person added in that Space themselves is not touched, and nothing waits when a
    /// page is held for the answer.
    #[test]
    fn their_own_is_left_alone() {
        let script = eval_params(&[Mirrored::new("mine".into(), true, false, vec![]), Mirrored::new("theirs".into(), true, false, vec![])], &["mine".into()], false);
        assert!(script.contains("want = [{") && script.contains("theirs") && !script.contains("\\\"id\\\":\\\"mine"), "{script}");
        assert!(script.contains("own.includes(i.id)") && script.contains("n < 0"), "{script}");
    }

    #[test]
    fn an_answer_is_read_and_a_failure_says_why() {
        let ok = r#"{"result":{"type":"string","value":"{\"running\":[\"a\"],\"missing\":[\"b\"],\"errors\":[]}"}}"#;
        assert_eq!(answer(true, ok).unwrap(), Answer { running: vec!["a".into()], missing: vec!["b".into()], errors: vec![] });
        assert!(answer(false, ok).is_err());
        assert!(answer(true, r#"{"exceptionDetails":{"text":"no dp"}}"#).unwrap_err().contains("no dp"));
    }
}
