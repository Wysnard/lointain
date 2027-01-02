//! Clearing Chromium's own copy of the history (each profile's `History` file) after the person
//! cleared Lointain's: what goes, and how, is [`lointain_core::history_sweep`].
//!
//! A removal waits while its Undo is on offer ([`State::sweep_history`]), then goes for good. It
//! is written to `history-sweep.json` from the moment it is made and taken off only once Chromium
//! did it in every profile, so quitting (or a crash) before then leaves it for the next start.
//!
//! Clearing everything also deletes the damaged databases Lointain set aside, which may hold old
//! addresses: at the same moment, once no Undo can bring the history back.
//!
//! Visits past `[history] keep_days` go the same way, with no Undo to wait for
//! ([`State::sweep_expired`]), once a day: a run may load every Space's profile.
//!
//! A run goes through the original profile and every Space's jar on disk that has a history,
//! open or not, archived or kept without a Space, one at a time: a page of Lointain's own small
//! extension, never shown (`engine::PageKey::Sweeper`), one DevTools call on it, then the page closes and
//! the next profile's opens. Nothing here runs, or costs a frame, while there is nothing to clear.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use lointain_core::history_sweep::{self as sweep, Sweep};
use lointain_engine::{Command, Event, PageKey};

use crate::drag::UndoKind;
use crate::history_store::{Answer, take};
use crate::state::State;

/// How long one profile may take to open and load the page, to answer, or to close it; and more
/// for each address, which Chromium writes to disk one by one.
const TIMEOUT: Duration = Duration::from_secs(20);
const PER_URL: Duration = Duration::from_millis(20);
const DAY: u64 = 86_400;
/// How often the page is loaded again in a profile that has not loaded the extension yet: each
/// try takes about a third of a second.
const TRIES: u32 = 30;

#[derive(Default)]
pub struct HistorySweeps {
    /// The last removal, while its Undo is on offer.
    waiting: Option<Sweep>,
    /// Removals to make in Chromium.
    due: Vec<Sweep>,
    run: Option<Run>,
    /// A profile could not be cleared: tried again with the next removal or at the next start, not
    /// every frame.
    failed: bool,
    /// Chromium holds nothing older than this (unix seconds), as `history-sweep.last` says.
    swept_to: u64,
    /// The damaged databases being deleted, for a sweep that says so.
    set_aside: Option<Answer<Vec<String>>>,
    /// Orphaned site favicons (`favicons/<host>.rgba` and `State::host_icons`) need pruning.
    prune_icons_pending: bool,
    /// The orphaned hosts being pruned on the history thread.
    prune_icons: Option<Answer<Vec<String>>>,
}

/// `due[..count]` being cleared, profile by profile.
struct Run {
    count: usize,
    /// The profiles still to do; the last is the one under way.
    jars: Vec<u64>,
    step: Step,
    since: Instant,
    /// Loads of the page in this profile that came too early.
    early: u32,
    ok: bool,
}

#[derive(PartialEq)]
enum Step {
    Loading,
    Asked(u64),
    Closing,
}

impl HistorySweeps {
    /// What a session left to clear, read at start: its Undo went with it.
    pub fn read(dir: &Path) -> HistorySweeps {
        let due: Vec<Sweep> = std::fs::read(file(dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let swept_to = std::fs::read_to_string(last_file(dir)).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
        let prune_icons_pending = !due.is_empty();
        HistorySweeps { due, swept_to, prune_icons_pending, ..Default::default() }
    }

    /// Nothing waits for its Undo or for Chromium.
    pub fn is_empty(&self) -> bool {
        self.waiting.is_none() && self.due.is_empty() && !self.prune_icons_pending && self.prune_icons.is_none()
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join("history-sweep.json")
}

fn last_file(dir: &Path) -> PathBuf {
    dir.join("history-sweep.last")
}

/// Writes the extension into the profile folder, for Chromium to load at start. `None` when it
/// could not be written (Chromium must not be pointed at half an extension).
pub fn install_extension(profile: &Path) -> Option<PathBuf> {
    let dir = profile.join("Lointain History");
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        for (name, text) in sweep::extension_files() {
            std::fs::write(dir.join(name), text)?;
        }
        Ok(())
    };
    match write() {
        Ok(()) => Some(dir),
        Err(e) => {
            eprintln!("lointain: clearing history will not reach Chromium's copy: {}: {e}", dir.display());
            None
        }
    }
}

impl State {
    /// Removes `sweep` from Chromium's history too, once the Undo just offered for it is gone.
    pub(crate) fn sweep_history(&mut self, sweep: Sweep) {
        let sweeps = &mut self.history_sweeps;
        if let Some(prev) = sweeps.waiting.replace(sweep) {
            sweeps.due.push(prev);
            sweeps.prune_icons_pending = true;
        }
        sweeps.failed = false;
        self.save_sweeps();
    }

    /// Schedules pruning of orphaned `favicons/<host>.rgba` files and `State::host_icons` entries
    /// once no history Undo is on offer.
    pub(crate) fn schedule_icon_prune(&mut self) {
        self.history_sweeps.prune_icons_pending = true;
    }

    /// Removes what is past its time from Chromium's history too. Not again within a day: the
    /// browser may start many times.
    pub(crate) fn sweep_expired(&mut self, sweep: Sweep) {
        let sweeps = &mut self.history_sweeps;
        let Some((_, to)) = sweep.range else { return };
        if (sweeps.swept_to..sweeps.swept_to.saturating_add(DAY)).contains(&to) {
            return;
        }
        // One that failed before is part of this one. A run counts on what it is clearing.
        if sweeps.run.is_none() {
            sweeps.due.retain(|x| !x.within(&sweep));
        }
        sweeps.due.push(sweep);
        sweeps.failed = false;
        self.save_sweeps();
    }

    /// Undo can still bring removed history back.
    pub(crate) fn history_undo_offered(&self) -> bool {
        self.toast.offers_undo() && matches!(self.undo.as_ref().map(|u| &u.kind), Some(UndoKind::HistoryRemoved { .. }))
    }

    /// Undo put the pages back: Chromium keeps its copy.
    pub(crate) fn keep_swept_history(&mut self) {
        if self.history_sweeps.waiting.take().is_some() {
            self.save_sweeps();
        }
    }

    fn save_sweeps(&self) {
        let sweeps = &self.history_sweeps;
        let path = file(&self.dir);
        let left: Vec<&Sweep> = sweeps.due.iter().chain(&sweeps.waiting).collect();
        let written = if left.is_empty() {
            std::fs::remove_file(&path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
        } else {
            let tmp = path.with_extension("json.tmp");
            serde_json::to_vec(&left).map_err(std::io::Error::other).and_then(|json| std::fs::write(&tmp, json)).and_then(|()| std::fs::rename(&tmp, &path))
        };
        // Headless scenes have no folder to write to.
        if let (Err(e), true) = (written, self.dir.is_dir()) {
            eprintln!("lointain: {}: {e}", path.display());
        }
    }
}

/// Moves on what waits: a removal whose Undo is gone, a run to start, one that hangs. Every frame.
pub fn poll(s: &mut State) {
    if s.history_sweeps.is_empty() {
        return;
    }
    if !s.history_undo_offered()
        && let Some(settled) = s.history_sweeps.waiting.take()
    {
        s.history_sweeps.due.push(settled);
        s.history_sweeps.prune_icons_pending = true;
    }
    drop_set_aside(s);
    prune_orphaned_icons(s);
    match &s.history_sweeps.run {
        None if s.engine_live && !s.history_sweeps.failed && !s.history_sweeps.due.is_empty() => {
            let gone = &s.jar_map.dropped;
            let mut jars = lointain_engine::jars_with_history(&s.dir.join("Profile"));
            // The folder of a jar let go is deleted whole at the next start.
            jars.retain(|j| *j == 0 || !gone.contains(j));
            let count = s.history_sweeps.due.len();
            s.history_sweeps.run = Some(Run { count, jars, step: Step::Loading, since: Instant::now(), early: 0, ok: true });
            open(s);
        }
        Some(run) => {
            let urls: usize = s.history_sweeps.due[..run.count].iter().map(|x| x.urls.len()).sum();
            if run.since.elapsed() > TIMEOUT + PER_URL * urls as u32 {
                match run.step {
                    // The page never said it closed: go on without it.
                    Step::Closing => next(s),
                    _ => close(s, false),
                }
            }
        }
        None => {}
    }
}

/// Time until the current history-sweep run times out, if one is active.
pub fn wake_in(s: &State) -> Option<Duration> {
    let run = s.history_sweeps.run.as_ref()?;
    let urls: usize = s.history_sweeps.due[..run.count].iter().map(|x| x.urls.len()).sum();
    let limit = TIMEOUT + PER_URL * urls as u32;
    Some(limit.saturating_sub(run.since.elapsed()).max(Duration::from_millis(50)))
}

/// Has the damaged databases deleted for a removal of everything, and notes once they are.
fn drop_set_aside(s: &mut State) {
    if !s.history_sweeps.due.iter().any(|x| x.set_aside) {
        return;
    }
    if s.history_sweeps.set_aside.is_none() {
        s.history_sweeps.set_aside = Some(s.history_store.delete_set_aside(&s.dir));
    }
    let Some(left) = take(&mut s.history_sweeps.set_aside) else { return };
    s.history_sweeps.due.iter_mut().for_each(|x| x.set_aside = false);
    s.save_sweeps();
    if !left.is_empty() {
        s.warn(format!("A damaged copy of your history could not be deleted: {}", left.join(", ")));
    }
}

/// Removes `favicons/<host>.rgba` files and `State::host_icons` entries for hosts that are no
/// longer in `history.db` or any non-private open, sleeping, pinned, kept, or archived tab.
fn prune_orphaned_icons(s: &mut State) {
    if s.history_sweeps.prune_icons_pending && s.history_sweeps.prune_icons.is_none() && !s.history_undo_offered() {
        s.history_sweeps.prune_icons_pending = false;
        let kept = s.kept_icon_hosts();
        let mem: Vec<String> = s
            .host_icons
            .keys()
            .filter(|h| !kept.contains(&h.to_ascii_lowercase()))
            .cloned()
            .collect();
        s.history_sweeps.prune_icons = Some(s.history_store.prune_icons(&s.dir, kept, mem));
    }
    let Some(drop_hosts) = take(&mut s.history_sweeps.prune_icons) else { return };
    if drop_hosts.is_empty() {
        return;
    }
    let kept_now = s.kept_icon_hosts();
    let recent_history: std::collections::HashSet<String> = s
        .history
        .iter()
        .filter_map(|h| lointain_core::url::host_str(&h.url))
        .map(str::to_ascii_lowercase)
        .collect();
    for host in drop_hosts {
        let lower = host.to_ascii_lowercase();
        if !kept_now.contains(&lower) && !recent_history.contains(&lower) {
            s.host_icons.remove(&host);
        }
    }
}

fn step(s: &mut State, step: Step) {
    if let Some(run) = &mut s.history_sweeps.run {
        (run.step, run.since) = (step, Instant::now());
    }
}

/// Opens the page in the profile under way, or ends the run when none is left.
fn open(s: &mut State) {
    let gone = &s.jar_map.dropped;
    let Some(run) = &mut s.history_sweeps.run else { return };
    // A Space deleted since the run began (by hand, or its time on the shelf was up): its folder
    // goes whole at the next start, and no page is opened in it again.
    while run.jars.last().is_some_and(|j| *j != 0 && gone.contains(j)) {
        run.jars.pop();
    }
    if let Some(&jar) = run.jars.last() {
        step(s, Step::Loading);
        s.engine.send(Command::CreateTab { tab: PageKey::Sweeper, url: sweep::PAGE_URL.into(), jar });
        return;
    }
    let Some(run) = s.history_sweeps.run.take() else { return };
    if run.ok {
        let done: Vec<Sweep> = s.history_sweeps.due.drain(..run.count).collect();
        s.save_sweeps();
        if let Some(to) = done.iter().filter_map(|x| x.expired_to()).max() {
            s.history_sweeps.swept_to = to;
            if let Err(e) = std::fs::write(last_file(&s.dir), to.to_string()) {
                eprintln!("lointain: history-sweep.last: {e}");
            }
        }
        eprintln!("lointain: Chromium's copy of the cleared history is gone");
    } else {
        s.history_sweeps.failed = true;
        s.warn("Chromium’s own copy of old or cleared history could not be deleted. Lointain tries again the next time it starts.");
    }
}

/// Closes the page of the profile under way, which is done (`ok`) or failed.
fn close(s: &mut State, ok: bool) {
    if let Some(run) = &mut s.history_sweeps.run {
        run.ok &= ok;
        if !ok {
            eprintln!("lointain: Chromium did not clear its history in jar {:?}", run.jars.last());
        }
    }
    step(s, Step::Closing);
    s.engine.send(Command::CloseTab(PageKey::Sweeper));
}

/// The profile under way is behind us: on to the next.
fn next(s: &mut State) {
    if let Some(run) = &mut s.history_sweeps.run {
        run.jars.pop();
        run.early = 0;
    }
    open(s);
}

/// An engine event about the page. True when the screen changed.
pub fn on_event(s: &mut State, e: &Event) -> bool {
    let Some(run) = &s.history_sweeps.run else { return false };
    match (e, &run.step) {
        (Event::Loading { loading: false, .. }, Step::Loading) => {
            let id = crate::ipc::next_cdp_id();
            let params = sweep::eval_params(&s.history_sweeps.due[..run.count]);
            step(s, Step::Asked(id));
            s.engine.send(Command::Cdp { id, tab: PageKey::Sweeper, method: "Runtime.evaluate".into(), params });
        }
        (Event::CdpResult { id, ok, result, .. }, Step::Asked(want)) if id == want && run.early < TRIES && sweep::too_early(*ok, result) => {
            if let Some(run) = &mut s.history_sweeps.run {
                run.early += 1;
            }
            step(s, Step::Loading);
            s.engine.send(Command::Reload(PageKey::Sweeper));
        }
        (Event::CdpResult { id, ok, result, .. }, Step::Asked(want)) if id == want => {
            let ok = sweep::done(*ok, result);
            if !ok {
                eprintln!("lointain: Chromium answered the clearing with {}", result.chars().take(300).collect::<String>());
            }
            close(s, ok);
        }
        (Event::Closed(_), Step::Closing) => next(s),
        // It went by itself: nothing left to close.
        (Event::Closed(_), _) => {
            if let Some(run) = &mut s.history_sweeps.run {
                run.ok = false;
            }
            next(s);
        }
        (Event::LoadFailed(..) | Event::Crashed(_) | Event::CrashedDetail { .. }, Step::Loading | Step::Asked(_)) => close(s, false),
        _ => return false,
    }
    s.history_sweeps.failed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_in_tracks_active_history_sweep_run_only() {
        let mut s = State::demo();
        assert_eq!(wake_in(&s), None, "idle history sweep schedules no wake");

        s.history_sweeps.due.push(Sweep::pages(&["https://example.com".into()]));
        s.history_sweeps.run = Some(Run {
            jars: vec![0],
            count: 1,
            step: Step::Loading,
            since: Instant::now(),
            early: 0,
            ok: true,
        });
        let w = wake_in(&s).expect("active sweep schedules timeout wake");
        assert!(w <= TIMEOUT + PER_URL * 2, "sweep wake bounded: {w:?}");

        s.history_sweeps.run = None;
        assert_eq!(wake_in(&s), None, "finished sweep schedules no wake");
    }
}
