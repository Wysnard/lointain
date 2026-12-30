//! The Web Store extensions of the first Space, in every Space (what and why:
//! [`lointain_core::ext_mirror`]). Settings → Extensions shows and changes the first Space's; this
//! makes the others match.
//!
//! [`write_files`] keeps the files Chromium installs from, off the UI thread, as the extensions
//! are read from disk. Then each open Space's profile gets Chromium's extension manager page,
//! never shown (`engine::MIRROR`), one DevTools call on it, and the page closes: when its first
//! page opens, and again when the first Space's extensions change. [`Kept`] says on disk how each
//! Space was last left. One that would let an extension run where it no longer may is held: its
//! pages wait for the answer. Nothing here runs, or costs a frame, while every open Space matches.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use lointain_core::ext_manage::MANAGER_URL;
use lointain_core::ext_mirror::{self as mirror, Mirrored};
use lointain_engine::{Command, Event, MIRROR};
use serde::{Deserialize, Serialize};

use crate::extensions::{ProfileTables, is_chromium_ext_id};
use crate::state::State;

/// How long the page may take to load, to answer (it waits up to 8 s for installs) or to close.
const TIMEOUT: Duration = Duration::from_secs(20);
/// A Space that could not be made to match is tried again after these.
const AGAIN: [Duration; 3] = [Duration::from_secs(15), Duration::from_secs(60), Duration::from_secs(300)];

const FOLDER: &str = "External Extensions";
/// Chromium's `ManifestLocation` of an extension the person installed from a store page.
const INSTALLED: i64 = 1;

// ---- What is on disk ----------------------------------------------------------------------------

/// How each jar was left, in `Profile/ext-mirror.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    jars: BTreeMap<u64, Jar>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Jar {
    /// Extensions the person added in this Space themselves, before they came from the first one:
    /// they keep the switch and the sites they have here, and stay when the first Space's go.
    own: BTreeSet<String>,
    /// The first Space's, as last matched here.
    matched: Vec<Mirrored>,
}

fn kept_file(profile: &Path) -> PathBuf {
    profile.join("ext-mirror.json")
}

impl Kept {
    /// `None`: there is a file, and it can't be read.
    fn read(profile: &Path) -> Option<Kept> {
        match std::fs::read(kept_file(profile)) {
            Ok(b) => serde_json::from_slice(&b).ok(),
            Err(e) => (e.kind() == std::io::ErrorKind::NotFound).then(Kept::default),
        }
    }

    fn write(&self, profile: &Path) {
        // Headless scenes have no folder to write to.
        if profile.is_dir()
            && let Err(e) = serde_json::to_vec(self).map_err(std::io::Error::other).and_then(|b| replace(&kept_file(profile), &b))
        {
            eprintln!("lointain: ext-mirror.json: {e}");
        }
    }
}

/// Writes `path` whole or not at all.
fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// Has the first Space ignore the files, before Chromium opens it. The engine sets the same
/// preference as Chromium runs, but Chromium reads it as the profile opens: were it lost (a new
/// or a repaired `Preferences`), the files would take the first Space's own extensions over, and
/// Chromium would remove them once it ignored the files again.
pub fn shield_first_space(profile: &Path) {
    if crate::extensions::read_profile_prefs_tables(profile).ignores_files {
        return;
    }
    let path = profile.join("Default/Preferences");
    let write = || -> std::io::Result<()> {
        let mut prefs: serde_json::Value = match std::fs::read(&path) {
            // One Chromium can't read either: it starts a new one, as with none.
            Ok(b) => serde_json::from_slice(&b).ok().filter(|v: &serde_json::Value| v.is_object()).unwrap_or_else(|| serde_json::json!({})),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
            Err(e) => return Err(e),
        };
        if !prefs["extensions"].is_object() {
            prefs["extensions"] = serde_json::json!({});
        }
        prefs["extensions"]["block_external_extensions"] = true.into();
        std::fs::create_dir_all(profile.join("Default"))?;
        replace(&path, prefs.to_string().as_bytes())
    };
    if let Err(e) = write() {
        eprintln!("lointain: {}: {e}", path.display());
    }
}

fn added_from_store(entry: &serde_json::Value) -> bool {
    entry["location"].as_i64() == Some(INSTALLED) && entry["from_webstore"] == true
}

/// Notes what the person added in the other Spaces themselves, before [`write_files`] has
/// Chromium treat it as one of the first Space's, and forgets the jars that are gone.
pub fn note_own(profile: &Path, jars: &[u64]) {
    let Some(mut kept) = Kept::read(profile) else { return };
    let before = kept.clone();
    kept.jars.retain(|j, _| jars.contains(j));
    for &j in jars.iter().filter(|j| **j != 0) {
        let dir = profile.join(format!("Jar-{j}"));
        let tables = crate::extensions::read_prefs_tables(&dir);
        let theirs = tables.settings.iter().flatten().filter(|(id, e)| added_from_store(e) && is_chromium_ext_id(id)).map(|(id, _)| id.clone());
        let jar = kept.jars.entry(j).or_default();
        jar.own.extend(theirs);
        jar.own.retain(|id| dir.join("Extensions").join(id).is_dir());
    }
    if kept != before {
        kept.write(profile);
    }
}

/// The first Space's Web Store extensions, on or off. `None` when that cannot be known: its
/// preferences were not read, or it does not ignore the files ([`shield_first_space`]).
pub fn from_store(tables: &ProfileTables, profile: &Path) -> Option<Vec<Mirrored>> {
    if !tables.ignores_files || tables.settings.is_empty() {
        return None;
    }
    let access = crate::ext_manager::read_profile_access_map_from_tables(&tables.settings, profile);
    let mut out: Vec<Mirrored> = vec![];
    for (id, entry) in tables.settings.iter().flatten() {
        let theme = || entry.pointer("/manifest/theme").is_some();
        if !added_from_store(entry) || !is_chromium_ext_id(id) || out.iter().any(|m| m.id == *id) || theme() {
            continue;
        }
        let off = entry["state"].as_i64().is_some_and(|st| st != 1) || entry["disable_reasons"].as_array().is_some_and(|r| !r.is_empty());
        let (withheld, sites) = access.get(id).map(|(a, _)| (a.withholding_permissions == Some(true), a.runtime_granted_hosts.clone())).unwrap_or_default();
        out.push(Mirrored::new(id.clone(), !off, withheld, sites));
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Some(out)
}

/// Makes the files in `profile` name what `store` does. Chromium removes an extension whose file
/// went, with the sign-in it holds in every other Space: so one is kept while the extension is on
/// disk in the first Space (a read may have come at a bad moment), or is another Space's own.
pub fn write_files(profile: &Path, store: Option<&[Mirrored]>) {
    let Some(store) = store else { return };
    let folder = profile.join(FOLDER);
    let write = || -> std::io::Result<()> {
        let kept = Kept::read(profile);
        let own = |id: &str| kept.as_ref().is_none_or(|k| k.jars.values().any(|j| j.own.contains(id)));
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".json").filter(|id| is_chromium_ext_id(id)) else { continue };
            if !store.iter().any(|m| m.id == id) && !profile.join("Default/Extensions").join(id).is_dir() && !own(id) {
                std::fs::remove_file(entry.path())?;
            }
        }
        if !store.is_empty() {
            std::fs::create_dir_all(&folder)?;
        }
        for m in store {
            let file = folder.join(format!("{}.json", m.id));
            if std::fs::read(&file).ok().as_deref() != Some(mirror::FILE.as_bytes()) {
                replace(&file, mirror::FILE.as_bytes())?;
            }
        }
        Ok(())
    };
    if let Err(e) = write() {
        eprintln!("lointain: Web Store extensions may not reach every Space: {}: {e}", folder.display());
    }
}

// ---- The other Spaces ---------------------------------------------------------------------------

#[derive(Default)]
pub struct ExtMirror {
    /// The first Space's extensions, as every Space is to have them.
    want: Vec<Mirrored>,
    kept: Kept,
    /// What is switched on in each jar: as Chromium said, or, before it did, what is on disk.
    running: HashMap<u64, HashSet<String>>,
    /// Jars made to match `want`.
    done: HashSet<u64>,
    /// Those that could not be: how often, and when last.
    failed: HashMap<u64, (usize, Instant)>,
    /// Jars whose pages wait for the answer.
    held: BTreeSet<u64>,
    /// Added while Lointain runs: Spaces already open get them at the next start.
    added: BTreeSet<String>,
    /// A page opened, `want` changed, or a try failed: some jar may not match.
    look: bool,
    run: Option<Run>,
}

struct Run {
    jar: u64,
    /// What it is being made to match.
    want: Vec<Mirrored>,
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
        ExtMirror { want, kept: Kept::read(profile).unwrap_or_default(), running, look: true, ..Default::default() }
    }

    /// Whether extension `id` is switched on in jar `jar`.
    pub fn runs_in(&self, jar: u64, id: &str) -> bool {
        self.running.get(&jar).is_some_and(|ids| ids.contains(id))
    }

    /// Whether jar `jar`, as last left, lets an extension run where it no longer may.
    fn too_wide(&self, jar: u64) -> bool {
        !self.done.contains(&jar) && self.kept.jars.get(&jar).is_some_and(|k| mirror::wider(&k.matched, &self.want))
    }
}

impl State {
    /// A page is about to be made in jar `jar`: its Space may be one that was not open yet.
    pub(crate) fn mirror_page_opens(&mut self, jar: u64) {
        let m = &mut self.ext_mirror;
        m.look = true;
        if jar != 0 && !m.failed.contains_key(&jar) && m.too_wide(jar) && m.held.insert(jar) {
            self.engine.send(Command::HoldJar(jar));
        }
    }

    /// The first Space's extensions, read from disk again. Chromium writes them there some
    /// seconds late: once it was asked itself ([`State::mirror_snapshot`]), only that counts.
    pub(crate) fn mirror_extensions(&mut self, store: Option<Vec<Mirrored>>) {
        if self.ext_bridge.snapshot.is_none()
            && let Some(store) = store
        {
            self.mirror_want(store);
        }
    }

    /// The first Space's extensions, as Chromium just said.
    pub(crate) fn mirror_snapshot(&mut self) {
        if let Some(snapshot) = &self.ext_bridge.snapshot {
            self.mirror_want(mirror::from_snapshot(snapshot));
        }
    }

    fn mirror_want(&mut self, want: Vec<Mirrored>) {
        let m = &mut self.ext_mirror;
        if m.want == want {
            return;
        }
        m.added.extend(want.iter().filter(|x| !m.want.iter().any(|w| w.id == x.id)).map(|x| x.id.clone()));
        m.want = want;
        m.done.clear();
        m.failed.clear();
        m.look = true;
    }

    fn release(&mut self, jar: u64) {
        if self.ext_mirror.held.remove(&jar) {
            self.engine.send(Command::ReleaseJar(jar));
        }
    }
}

/// Starts on the next Space that may not match, and lets go of one that hangs. Every frame.
pub fn poll(s: &mut State) {
    if let Some(run) = &s.ext_mirror.run {
        if run.since.elapsed() > TIMEOUT {
            match run.step {
                Step::Closing => s.ext_mirror.run = None,
                _ => {
                    fail(s, "no answer");
                }
            }
        }
        return;
    }
    if !s.ext_mirror.look || !s.engine_live {
        return;
    }
    let open: BTreeSet<u64> = s.page_jars.values().flatten().map(|j| j.0).filter(|j| *j != 0).collect();
    // The Space was deleted, or its page went before it was made.
    for gone in s.ext_mirror.held.difference(&open).copied().collect::<Vec<_>>() {
        s.release(gone);
    }
    let m = &s.ext_mirror;
    let nothing = m.want.is_empty() && m.running.values().all(|r| r.is_empty()) && m.held.is_empty();
    let mut left: Vec<u64> = open.into_iter().filter(|j| !nothing && !m.done.contains(j) && m.failed.get(j).is_none_or(|(n, _)| *n <= AGAIN.len())).collect();
    left.sort_by_key(|j| !m.held.contains(j));
    let Some(&jar) = left.iter().find(|j| m.failed.get(j).is_none_or(|(n, at)| at.elapsed() > AGAIN[n - 1])) else {
        // One to try again later keeps this looking.
        s.ext_mirror.look = !left.is_empty();
        return;
    };
    s.ext_mirror.run = Some(Run { jar, want: s.ext_mirror.want.clone(), step: Step::Loading, since: Instant::now() });
    s.engine.send(Command::CreateTab { tab: MIRROR, url: MANAGER_URL.into(), jar });
}

/// Time until the current extension-mirror run times out or an open failed jar retries, if any.
pub fn wake_in(s: &State) -> Option<Duration> {
    if let Some(run) = &s.ext_mirror.run {
        return Some(TIMEOUT.saturating_sub(run.since.elapsed()).max(Duration::from_millis(50)));
    }
    if !s.ext_mirror.look || !s.engine_live {
        return None;
    }
    let open: BTreeSet<u64> = s.page_jars.values().flatten().map(|j| j.0).filter(|j| *j != 0).collect();
    s.ext_mirror
        .failed
        .iter()
        .filter(|(jar, (n, _))| open.contains(jar) && !s.ext_mirror.done.contains(jar) && *n <= AGAIN.len())
        .map(|(_, (n, at))| AGAIN[n - 1].saturating_sub(at.elapsed()).max(Duration::from_millis(50)))
        .min()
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

/// The Space under way could not be made to match: it is tried again later, and its pages open.
/// True when it said so on screen.
fn fail(s: &mut State, why: &str) -> bool {
    let Some(jar) = s.ext_mirror.run.as_ref().map(|r| r.jar) else { return false };
    eprintln!("lointain: the extensions in jar {jar} are not as in the first Space: {why}");
    again(s, jar);
    let held = s.ext_mirror.held.contains(&jar);
    if held {
        s.warn("Lointain could not update the extensions in this Space. They may still run on sites you no longer allow.");
        s.release(jar);
    }
    close(s);
    held
}

fn again(s: &mut State, jar: u64) {
    let tries = s.ext_mirror.failed.get(&jar).map_or(0, |(n, _)| *n);
    s.ext_mirror.failed.insert(jar, (tries + 1, Instant::now()));
}

/// An engine event about the page. True when the screen changed.
pub fn on_event(s: &mut State, e: &Event) -> bool {
    let Some(run) = &s.ext_mirror.run else { return false };
    let jar = run.jar;
    match (e, &run.step) {
        (Event::Loading { loading: false, .. }, Step::Loading) => {
            let id = crate::ipc::next_cdp_id();
            let own: Vec<String> = s.ext_mirror.kept.jars.get(&jar).map(|k| k.own.iter().cloned().collect()).unwrap_or_default();
            // Pages that wait are not kept for a download.
            let params = mirror::eval_params(&run.want, &own, !s.ext_mirror.held.contains(&jar));
            step(s, Step::Asked(id));
            s.engine.send(Command::Cdp { id, tab: MIRROR, method: "Runtime.evaluate".into(), params });
        }
        (Event::CdpResult { id, ok, result, .. }, Step::Asked(want)) if id == want => match mirror::answer(*ok, result) {
            Ok(a) => {
                let changed = take(s, jar, a);
                close(s);
                return changed;
            }
            Err(e) => return fail(s, &e),
        },
        (Event::Closed(_), Step::Closing) => s.ext_mirror.run = None,
        // It went by itself.
        (Event::Closed(_), _) => {
            let said = fail(s, "its page closed");
            s.ext_mirror.run = None;
            return said;
        }
        (Event::LoadFailed(..) | Event::Crashed(_) | Event::CrashedDetail { .. }, Step::Loading | Step::Asked(_)) => return fail(s, "its page failed"),
        _ => {}
    }
    false
}

/// What jar `jar` has now. Says once, for all Spaces, which new ones are still to come.
fn take(s: &mut State, jar: u64, a: mirror::Answer) -> bool {
    let want = s.ext_mirror.run.as_ref().map(|r| r.want.clone()).unwrap_or_default();
    for e in &a.errors {
        eprintln!("lointain: extension in jar {jar} switched off, not as in the first Space: {e}");
    }
    if a.errors.is_empty() {
        // Nothing here is wider than `want` now, whatever is still to come.
        let kept = &mut s.ext_mirror.kept.jars.entry(jar).or_default().matched;
        if *kept != want {
            *kept = want.clone();
            s.ext_mirror.kept.write(&s.dir.join("Profile"));
        }
    }
    if a.errors.is_empty() && a.missing.is_empty() && want == s.ext_mirror.want {
        s.ext_mirror.done.insert(jar);
        s.ext_mirror.failed.remove(&jar);
    } else if want == s.ext_mirror.want {
        again(s, jar);
    }
    // One that was refused is off. If the first Space's changed meanwhile, that is matched first.
    if want == s.ext_mirror.want || !s.ext_mirror.too_wide(jar) {
        s.release(jar);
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

        // Cut short, it is written again.
        std::fs::write(file(UB), "").unwrap();
        write_files(&profile, Some(&[Mirrored::new(UB.into(), true, false, vec![])]));
        assert_eq!(std::fs::read_to_string(file(UB)).unwrap(), mirror::FILE);

        // Work had it before: Chromium would remove Work's with the file.
        let prefs = serde_json::json!({ "extensions": { "settings": { UB: { "location": 1, "from_webstore": true } } } });
        std::fs::create_dir_all(profile.join("Jar-1/Extensions").join(UB)).unwrap();
        std::fs::write(profile.join("Jar-1/Secure Preferences"), prefs.to_string()).unwrap();
        note_own(&profile, &[1]);
        // Since then Chromium has it down as one of the first Space's.
        std::fs::write(profile.join("Jar-1/Secure Preferences"), prefs.to_string().replace("\"location\":1", "\"location\":6")).unwrap();
        note_own(&profile, &[1]);
        write_files(&profile, Some(&[]));
        assert!(file(UB).exists(), "it is Work's own");
        std::fs::write(kept_file(&profile), "{").unwrap();
        write_files(&profile, Some(&[]));
        assert!(file(UB).exists(), "whose it is can't be read");
        std::fs::remove_file(kept_file(&profile)).unwrap();
        write_files(&profile, Some(&[]));
        assert!(!file(UB).exists());
        std::fs::remove_dir_all(&profile).unwrap();
    }

    /// Without it, Chromium would hand the first Space's own extensions to the files, and remove
    /// them later: whatever became of the preferences, the rest of them stays.
    #[test]
    fn the_first_space_ignores_the_files_from_its_first_moment() {
        let profile = std::env::temp_dir().join(format!("lointain-ext-shield-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        let path = profile.join("Default/Preferences");
        for (had, keeps) in [(None, None), (Some("{ cut sh"), None), (Some(r#"{"a":{"b":1.5},"extensions":{"x":[1]}}"#), Some(("/a/b", 1.5)))] {
            if let Some(had) = had {
                std::fs::write(&path, had).unwrap();
            }
            shield_first_space(&profile);
            assert!(crate::extensions::read_profile_prefs_tables(&profile).ignores_files, "{had:?}");
            let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            if let Some((at, want)) = keeps {
                assert_eq!(v.pointer(at).and_then(|x| x.as_f64()), Some(want));
                assert_eq!(v["extensions"]["x"][0], 1);
            }
        }
        std::fs::remove_dir_all(&profile).unwrap();
    }

    #[test]
    fn wake_in_tracks_open_failed_jars_and_ignores_closed_spaces() {
        let mut s = State::demo();
        s.engine_live = true;
        s.ext_mirror.look = true;
        assert_eq!(wake_in(&s), None, "idle mirror asks for no wake");

        // Failed jar 99 whose Space has no open pages must NOT wake the UI (prevents 50ms spin).
        s.ext_mirror.failed.insert(99, (1, Instant::now() - Duration::from_secs(60)));
        assert_eq!(wake_in(&s), None, "closed Space failed jar must not schedule a wake");

        // Failed jar 1 that IS open in page_jars schedules a bounded retry wake.
        let t = s.b.current().active.unwrap();
        s.page_jars.insert(t, Some(lointain_core::JarId(1)));
        s.ext_mirror.failed.insert(1, (1, Instant::now()));
        let w = wake_in(&s).expect("open failed jar must schedule a retry wake");
        assert!(w <= AGAIN[0], "retry wake within backoff window: {w:?}");
    }
}
