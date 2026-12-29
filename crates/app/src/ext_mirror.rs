//! The Web Store extensions of the first Space, in every Space (what and why:
//! [`lointain_core::ext_mirror`]). Settings → Extensions shows and changes the first Space's; this
//! makes the others match.
//!
//! [`write_files`] keeps the files Chromium installs from, off the UI thread, as the extensions
//! are read from disk. Then each open Space's profile gets Chromium's extension manager page once,
//! never shown (`engine::MIRROR`), one DevTools call on it, and the page closes: when its first
//! page opens, and again when the first Space's extensions change. Nothing here runs, or costs a
//! frame, while every open Space matches.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use lointain_core::ext_manage::MANAGER_URL;
use lointain_core::ext_mirror::{self as mirror, Mirrored};
use lointain_engine::{Command, Event, MIRROR};

use crate::extensions::{ProfileTables, is_chromium_ext_id};
use crate::state::State;

/// How long the page may take to load, to answer (it waits up to 15 s for installs) or to close.
const TIMEOUT: Duration = Duration::from_secs(30);

const FOLDER: &str = "External Extensions";
/// Chromium's `ManifestLocation` of an extension the person installed from a store page.
const INSTALLED: i64 = 1;

/// The first Space's Web Store extensions, on or off. `None` when that cannot be known: its
/// preferences were not read, or it does not yet ignore the files ([`write_files`]) that would
/// then take its own extensions over.
pub fn from_store(tables: &ProfileTables, profile: &Path) -> Option<Vec<Mirrored>> {
    if !tables.ignores_files || tables.settings.is_empty() {
        return None;
    }
    let access = crate::ext_manager::read_profile_access_map_from_tables(&tables.settings, profile);
    let mut out: Vec<Mirrored> = vec![];
    for (id, entry) in tables.settings.iter().flatten() {
        let theme = || entry.pointer("/manifest/theme").is_some();
        let store = entry["location"].as_i64() == Some(INSTALLED) && entry["from_webstore"] == true;
        if !store || !is_chromium_ext_id(id) || out.iter().any(|m| m.id == *id) || theme() {
            continue;
        }
        let off = entry["state"].as_i64().is_some_and(|st| st != 1) || entry["disable_reasons"].as_array().is_some_and(|r| !r.is_empty());
        let (withheld, sites) = access.get(id).map(|(a, _)| (a.withholding_permissions == Some(true), a.runtime_granted_hosts.clone())).unwrap_or_default();
        out.push(Mirrored::new(id.clone(), !off, withheld, sites));
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Some(out)
}

/// Makes the files in `profile` name what `store` does. One whose extension is still on disk in
/// the first Space is kept whatever `store` says: Chromium removes an extension whose file went,
/// with the sign-in it holds in every other Space, and a read may have come at a bad moment.
pub fn write_files(profile: &Path, store: Option<&[Mirrored]>) {
    let Some(store) = store else { return };
    let folder = profile.join(FOLDER);
    let write = || -> std::io::Result<()> {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".json").filter(|id| is_chromium_ext_id(id)) else { continue };
            if !store.iter().any(|m| m.id == id) && !profile.join("Default/Extensions").join(id).is_dir() {
                std::fs::remove_file(entry.path())?;
            }
        }
        if !store.is_empty() {
            std::fs::create_dir_all(&folder)?;
        }
        for m in store {
            let file = folder.join(format!("{}.json", m.id));
            if !file.exists() {
                std::fs::write(file, mirror::FILE)?;
            }
        }
        Ok(())
    };
    if let Err(e) = write() {
        eprintln!("lointain: Web Store extensions may not reach every Space: {}: {e}", folder.display());
    }
}

#[derive(Default)]
pub struct ExtMirror {
    /// The first Space's extensions, as every Space is to have them.
    want: Vec<Mirrored>,
    /// What is switched on in each jar: as Chromium said, or, before it did, what is on disk.
    running: HashMap<u64, HashSet<String>>,
    /// Jars made to match `want`, or tried.
    done: HashSet<u64>,
    /// Added while Lointain runs: Spaces already open get them at the next start.
    added: BTreeSet<String>,
    /// A page opened, or `want` changed: some jar may not match.
    look: bool,
    run: Option<Run>,
}

struct Run {
    jar: u64,
    step: Step,
    since: Instant,
}

#[derive(PartialEq)]
enum Step {
    Loading,
    Asked(u64),
    Closing,
}

impl ExtMirror {
    /// What each jar had when Lointain last ran, so its buttons are there from the first frame.
    pub fn at_start(profile: &Path, store: Option<Vec<Mirrored>>, jars: &[u64]) -> ExtMirror {
        let want = store.unwrap_or_default();
        let has = |jar: u64, id: &str| profile.join(format!("Jar-{jar}/Extensions/{id}")).is_dir();
        let running = jars.iter().map(|&j| (j, want.iter().filter(|m| m.on && has(j, &m.id)).map(|m| m.id.clone()).collect())).collect();
        ExtMirror { want, running, look: true, ..Default::default() }
    }

    /// Whether extension `id` is switched on in jar `jar`.
    pub fn runs_in(&self, jar: u64, id: &str) -> bool {
        self.running.get(&jar).is_some_and(|ids| ids.contains(id))
    }

    /// A page opened: its Space may be one that was not open yet.
    pub(crate) fn page_opened(&mut self) {
        self.look = true;
    }
}

impl State {
    /// The first Space's extensions, read again.
    pub(crate) fn mirror_extensions(&mut self, store: Option<Vec<Mirrored>>) {
        let m = &mut self.ext_mirror;
        let Some(store) = store.filter(|s| *s != m.want) else { return };
        m.added.extend(store.iter().filter(|x| !m.want.iter().any(|w| w.id == x.id)).map(|x| x.id.clone()));
        m.want = store;
        m.done.clear();
        m.look = true;
    }
}

/// Starts on the next Space that may not match, and lets go of one that hangs. Every frame.
pub fn poll(s: &mut State) {
    if let Some(run) = &s.ext_mirror.run {
        if run.since.elapsed() > TIMEOUT {
            eprintln!("lointain: Chromium's extensions in jar {} did not answer", run.jar);
            match run.step {
                Step::Closing => s.ext_mirror.run = None,
                _ => close(s),
            }
        }
        return;
    }
    if !s.ext_mirror.look || !s.engine_live {
        return;
    }
    let m = &s.ext_mirror;
    let nothing = m.want.is_empty() && m.running.values().all(|r| r.is_empty());
    let next = s.page_jars.values().flatten().map(|j| j.0).find(|j| *j != 0 && !m.done.contains(j)).filter(|_| !nothing);
    let Some(jar) = next else {
        s.ext_mirror.look = false;
        return;
    };
    s.ext_mirror.done.insert(jar);
    s.ext_mirror.run = Some(Run { jar, step: Step::Loading, since: Instant::now() });
    s.engine.send(Command::CreateTab { tab: MIRROR, url: MANAGER_URL.into(), jar });
}

fn step(s: &mut State, step: Step) {
    if let Some(run) = &mut s.ext_mirror.run {
        (run.step, run.since) = (step, Instant::now());
    }
}

fn close(s: &mut State) {
    step(s, Step::Closing);
    s.engine.send(Command::CloseTab(MIRROR));
}

/// An engine event about the page. True when the screen changed.
pub fn on_event(s: &mut State, e: &Event) -> bool {
    let Some(run) = &s.ext_mirror.run else { return false };
    let jar = run.jar;
    match (e, &run.step) {
        (Event::Loading { loading: false, .. }, Step::Loading) => {
            let id = crate::ipc::next_cdp_id();
            let params = mirror::eval_params(&s.ext_mirror.want);
            step(s, Step::Asked(id));
            s.engine.send(Command::Cdp { id, tab: MIRROR, method: "Runtime.evaluate".into(), params });
        }
        (Event::CdpResult { id, ok, result, .. }, Step::Asked(want)) if id == want => {
            let answer = mirror::answer(*ok, result);
            close(s);
            return match answer {
                Ok(a) => take(s, jar, a),
                Err(e) => {
                    eprintln!("lointain: Chromium did not match the extensions in jar {jar}: {e}");
                    false
                }
            };
        }
        // Gone, asked to or by itself.
        (Event::Closed(_), _) => s.ext_mirror.run = None,
        (Event::LoadFailed(..) | Event::Crashed(_) | Event::CrashedDetail { .. }, Step::Loading | Step::Asked(_)) => close(s),
        _ => {}
    }
    false
}

/// What jar `jar` has now. Says once, for all Spaces, which new ones are still to come.
fn take(s: &mut State, jar: u64, a: mirror::Answer) -> bool {
    for e in &a.errors {
        eprintln!("lointain: extension in jar {jar} not as in the first Space: {e}");
    }
    let late: Vec<String> = a.missing.iter().filter(|id| s.ext_mirror.added.remove(*id)).cloned().collect();
    let names: Vec<&str> = s.extensions.iter().filter(|e| late.contains(&e.id)).map(|e| e.name.as_str()).collect();
    let say = (!names.is_empty()).then(|| format!("{} will be in your other Spaces the next time Lointain starts", names.join(", ")));
    let running: HashSet<String> = a.running.into_iter().collect();
    let changed = s.ext_mirror.running.insert(jar, running.clone()) != Some(running) || say.is_some();
    if let Some(say) = say {
        s.notify(say);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    const BW: &str = "nngceckbapebfimnlniiiahkandclblb";
    const UB: &str = "ddkjiahejlhfcafbddmgiahcphecmpfh";

    fn tables(settings: serde_json::Value, ignores_files: bool) -> ProfileTables {
        ProfileTables { settings: vec![settings.as_object().unwrap().clone()], ignores_files }
    }

    #[test]
    fn only_the_persons_store_extensions_are_mirrored_as_they_are() {
        let settings = serde_json::json!({
            BW: { "location": 1, "from_webstore": true, "withholding_permissions": true, "runtime_granted_permissions": { "explicit_host": ["https://bank.example/*"], "scriptable_host": ["https://bank.example/*"] } },
            UB: { "location": 1, "from_webstore": true, "disable_reasons": [1] },
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa": { "location": 4, "from_webstore": false },
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb": { "location": 1, "from_webstore": true, "manifest": { "theme": {} } },
            "cccccccccccccccccccccccccccccccc": { "location": 5, "from_webstore": true },
        });
        let got = from_store(&tables(settings.clone(), true), Path::new("/nonexistent")).unwrap();
        assert_eq!(got, vec![Mirrored::new(UB.into(), false, false, vec![]), Mirrored::new(BW.into(), true, true, vec!["https://bank.example/*".into()])]);
        assert_eq!(from_store(&tables(settings, false), Path::new("/nonexistent")), None, "the first Space would lose its own to the files");
        assert_eq!(from_store(&ProfileTables { settings: vec![], ignores_files: true }, Path::new("/nonexistent")), None, "nothing read is not nothing installed");
    }

    #[test]
    fn a_file_goes_only_with_its_extension() {
        let profile = std::env::temp_dir().join(format!("lointain-ext-mirror-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        let file = |id: &str| profile.join(FOLDER).join(format!("{id}.json"));
        let on_disk = profile.join("Default/Extensions").join(BW);
        std::fs::create_dir_all(&on_disk).unwrap();
        write_files(&profile, None);
        write_files(&profile, Some(&[]));
        assert!(!profile.join(FOLDER).exists(), "nothing to say, nothing made");
        write_files(&profile, Some(&[Mirrored::new(BW.into(), true, false, vec![])]));
        assert_eq!(std::fs::read_to_string(file(BW)).unwrap(), mirror::FILE);
        std::fs::write(profile.join(FOLDER).join("notes.txt"), "").unwrap();
        write_files(&profile, None);
        write_files(&profile, Some(&[]));
        assert!(file(BW).exists(), "still installed in the first Space: a read at a bad moment");
        std::fs::remove_dir_all(&on_disk).unwrap();
        write_files(&profile, Some(&[]));
        assert!(!file(BW).exists() && profile.join(FOLDER).join("notes.txt").exists());
        std::fs::remove_dir_all(&profile).unwrap();
    }
}
