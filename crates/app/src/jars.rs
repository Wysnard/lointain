//! Each space's cookie jar, on the app's side: which jar a page is made in, reopening a page
//! whose tab moved to a space with another jar, and letting a jar go (a space deleted, or its
//! logins cleared). The jars themselves are in `lointain_core::model::jars` (which space has
//! which) and `lointain_engine::jars` (their folders); Chromium makes one profile per jar.
//!
//! A page cannot change jars while it lives, so a tab moved to another space has its page let
//! go (as a sleeping tab's is) and made again in the new jar when it is next in view. The move's
//! toast says so: "Moved to Work · reloaded with Work's logins".

use crate::look::Text;
use lointain_core::{FolderId, JarId, Space, SpaceId, TabId};
use lointain_engine::{Command, TabKey};
use lointain_ui::button::Button;
use rune::{El, Tx, col, icon, row, text};

use crate::drag::Spot;
use crate::icons;
use crate::look::Look;
use crate::state::State;

/// A move between Spaces, kept while its pages are asked whether they are busy, and run again
/// once they answered (or the person confirmed). Each names the entry point it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveOp {
    /// A tab dropped in the sidebar (on a Space dot, or in another Space's list), or the bar's
    /// "Move tab to <Space>", with the Space it was going to when asked: a replay lands it there
    /// even if another Space is on screen by then.
    Drop(TabId, Spot, SpaceId),
    /// The tab menu's Move to Space.
    Menu(TabId, SpaceId),
    /// The selected tabs as they were when asked (in order), from their Space to the other: a
    /// replay moves exactly those, whatever is selected by then.
    Selected(Vec<TabId>, SpaceId, SpaceId),
    /// A folder dropped on a Space dot.
    DropFolder(FolderId, Spot),
    /// The folder menu's Move to Space.
    MenuFolder(FolderId, SpaceId),
}

/// A move waiting for its open pages' answers to the busy question.
#[derive(Clone, Debug)]
pub struct PendingMove {
    pub op: MoveOp,
    pub req: u64,
    pub dst: SpaceId,
    /// Pages not answered yet.
    pub waiting: Vec<TabId>,
    /// Pages that said they are busy, with why (`BusyReason`) when they said.
    pub busy: Vec<(TabId, Option<String>)>,
    /// When the question went out (set at the first poll after it, which has a clock).
    pub since: Option<f64>,
}

/// The busy question's req for a move: far above the sleeping tabs' own, so the two never meet.
pub const MOVE_REQ_BASE: u64 = 1 << 40;

/// How long a move waits for a page that does not answer (a dialog holds it) before it asks.
pub const MOVE_ANSWER_SECS: f64 = 2.0;

/// The words for a busy reason, as "It's …".
fn busy_words(why: Option<&str>) -> &'static str {
    match why {
        Some("in a call") => "in a call",
        Some("downloading") => "downloading a file",
        Some("playing") => "playing media",
        Some("typing") => "holding text you typed",
        Some("guarded") => "asking to keep unsaved changes",
        Some("not answering") => "not answering",
        _ => "busy",
    }
}

impl State {
    /// Before a move to `dst` that would reload open pages in another jar: asks each page
    /// whether it is busy and holds the move (true) until they answer; false to go ahead now
    /// (nothing open would reload, or the move was already answered or confirmed).
    pub(crate) fn hold_move(&mut self, op: MoveOp, tabs: &[TabId], dst: SpaceId) -> bool {
        if std::mem::take(&mut self.move_approved) {
            return false;
        }
        // One question at a time, and moves in the order they were made: while one waits (or
        // others wait their turn), this one waits too, even with no page to ask about, and runs
        // once those before it settle. A move the queue replays is not queued again.
        // The busy question's confirmation counts as waiting too: the held move is still to come.
        let asking = matches!(self.confirm, Some(crate::confirm::SpaceConfirm::MoveBusy { .. }));
        if !self.draining_moves && (self.pending_move.is_some() || asking || !self.queued_moves.is_empty()) {
            self.queued_moves.push_back(op);
            return true;
        }
        let dst_jar = self.b.space_jar(dst);
        let pages: Vec<TabId> = tabs.iter().copied().filter(|t| self.created.contains(t) && self.page_jars.get(t).is_some_and(|j| *j != dst_jar)).collect();
        if pages.is_empty() {
            return false;
        }
        self.next_move_req += 1;
        let req = MOVE_REQ_BASE + self.next_move_req;
        for t in &pages {
            self.engine.send(Command::AskBusy { tab: t.0, req });
        }
        self.pending_move = Some(PendingMove { op, req, dst, waiting: pages, busy: vec![], since: None });
        true
    }

    /// A page said why it is busy (just before it says it is).
    pub(crate) fn on_move_busy_reason(&mut self, tab: TabKey, req: u64, why: String) {
        if let Some(p) = self.pending_move.as_mut().filter(|p| p.req == req) {
            p.busy.push((TabId(tab), Some(why)));
        }
    }

    /// A page answered the move's busy question. When every page has: move at once if none is
    /// busy, else ask the person.
    pub(crate) fn on_move_busy(&mut self, tab: TabKey, req: u64, busy: bool, tx: &mut Tx) -> bool {
        let Some(p) = self.pending_move.as_mut().filter(|p| p.req == req) else { return false };
        let id = TabId(tab);
        p.waiting.retain(|t| *t != id);
        if busy && !p.busy.iter().any(|(t, _)| *t == id) {
            p.busy.push((id, None));
        }
        if !p.waiting.is_empty() {
            return false;
        }
        self.settle_move(tx);
        true
    }

    /// Every page answered, or the wait ran out: move, or ask first.
    fn settle_move(&mut self, tx: &mut Tx) {
        let Some(mut p) = self.pending_move.take() else { return };
        // The destination went (deleted, archived) while the pages answered: nothing to move.
        if self.b.space(p.dst).is_none_or(|s| s.private) {
            self.next_queued_move(tx);
            return;
        }
        // A tab closed while it was asked is no reason to ask.
        p.busy.retain(|(t, _)| self.b.tab(*t).is_some());
        if p.busy.is_empty() {
            self.run_move(p.op, tx);
            return;
        }
        let (first, why) = p.busy[0].clone();
        let title = self.b.tab(first).map(|t| t.label()).unwrap_or_default();
        let dst_name = self.b.space(p.dst).map(|s| s.name.clone()).unwrap_or_default();
        self.open_move_busy_popup(p.op, title, busy_words(why.as_deref()).to_string(), dst_name, p.busy.len() - 1, tx);
    }

    /// The frame loop's part: a page that has not answered in [`MOVE_ANSWER_SECS`] counts as
    /// busy ("not answering"). One check when no move waits.
    pub(crate) fn poll_pending_move(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let Some(p) = self.pending_move.as_mut() else {
            // If a MoveBusy confirmation was dismissed quietly (Ctrl+Tab, context menu, space
            // switch, etc.), drain waiting moves once no modal/switcher/menu is active so we
            // neither strand the queue nor interrupt an active switcher or spin idle frames.
            if !self.queued_moves.is_empty()
                && !self.bar.open
                && self.confirm.is_none()
                && !self.switcher.is_active()
                && self.tab_menu.is_none()
                && self.page_menu.is_none()
                && self.link_preview.is_none()
                && self.site_info.is_none()
            {
                self.next_queued_move(tx);
                return true;
            }
            return false;
        };
        let since = match p.since {
            Some(since) => since,
            None => {
                // The first frame after the question: wake when the wait runs out, even if
                // nothing else wakes the loop.
                p.since = Some(clock);
                tx.wake_at(clock + MOVE_ANSWER_SECS);
                clock
            }
        };
        if clock - since < MOVE_ANSWER_SECS {
            return false;
        }
        let late: Vec<TabId> = std::mem::take(&mut p.waiting);
        for t in late {
            if !p.busy.iter().any(|(b, _)| *b == t) {
                p.busy.push((t, Some("not answering".into())));
            }
        }
        self.settle_move(tx);
        true
    }

    /// After a page loads: when it asks you to sign in (by its address), ask the other Spaces'
    /// jars whether this site has cookies there. Never in private browsing; once per page and
    /// host; nothing at all for any other page (no idle cost).
    pub fn ask_signed_in_elsewhere(&mut self, id: TabId) {
        let Some(t) = self.b.tab(id) else { return };
        if self.b.is_private(id) || !lointain_core::url::is_sign_in_page(&t.url) {
            return;
        }
        let Some(host) = lointain_core::url::host(&t.url) else { return };
        let Some(own) = self.b.tab_jar(id) else { return };
        if self.hinted.contains(&(id, host)) || self.hint_questions.values().any(|t| *t == id) {
            return;
        }
        let jars: Vec<u64> = self.b.spaces.iter().filter(|s| !s.private && s.jar != own).map(|s| s.jar.0).collect();
        if jars.is_empty() {
            return;
        }
        self.next_move_req += 1;
        let req = MOVE_REQ_BASE + self.next_move_req;
        self.hint_questions.insert(req, id);
        let url = t.url.clone();
        self.engine.send(Command::CookiesElsewhere { tab: id.0, url, jars, req });
    }

    /// The other jars answered: when one holds the site's cookies, say so, quietly, with a way
    /// to open the page in that Space ("You may be signed in to github.com in Personal").
    pub(crate) fn on_cookies_elsewhere(&mut self, tab: TabKey, req: u64, jars: Vec<u64>) -> bool {
        if self.hint_questions.get(&req) != Some(&TabId(tab)) {
            return false;
        }
        self.hint_questions.remove(&req);
        let id = TabId(tab);
        if !self.has_live_page(id) {
            return false;
        }
        let Some(t) = self.b.tab(id) else { return false };
        // Only while the page is still the one on screen, still a sign-in page; a page out of
        // view is asked again at its next load.
        if self.b.current().active != Some(id) || !lointain_core::url::is_sign_in_page(&t.url) {
            return false;
        }
        let host = lointain_core::url::host(&t.url).unwrap_or_default();
        // Answered on screen: once per page and site, whatever the answer.
        self.hinted.insert((id, host.clone()));
        let Some(sp) = self.b.spaces.iter().find(|s| !s.private && jars.contains(&s.jar.0)) else { return false };
        let toast = lointain_core::toast::Toast::info(format!("You may be signed in to {host} in {}", sp.name))
            .with_action(lointain_core::toast::ToastAction::OpenInSpace { space: sp.id.0, url: t.url.clone() });
        self.push_toast(toast);
        true
    }

    /// Opens `url` as a new tab in Space `space` and goes there (the sign-in hint's action).
    pub(crate) fn open_in_space(&mut self, space: SpaceId, url: &str, tx: &mut Tx) {
        if self.b.space(space).is_none_or(|s| s.private) {
            return;
        }
        let url = url.to_string();
        self.switch_space(space);
        self.open_tab(&url);
        tx.animated();
    }

    /// Runs a held move now, without asking again, then the next move that waited its turn.
    pub fn run_move(&mut self, op: MoveOp, tx: &mut Tx) {
        self.move_approved = true;
        self.dispatch_move(op);
        self.move_approved = false;
        tx.animated();
        self.next_queued_move(tx);
    }

    /// Makes `op` as its entry point does (a move that needs it asks its pages first).
    fn dispatch_move(&mut self, op: MoveOp) {
        match op {
            // A drop in a list lands in the Space that was on screen when it was made.
            MoveOp::Drop(tab, at, dst) if !matches!(at, Spot::Space(_)) && self.b.active_space != dst => self.drop_tab(tab, Spot::Space(dst)),
            MoveOp::Drop(tab, at, _) => self.drop_tab(tab, at),
            MoveOp::Menu(tab, dst) => self.move_tab_to_space_by_id(tab, dst),
            MoveOp::Selected(tabs, from, dst) => self.move_tabs_from_space(from, tabs, dst),
            // A folder only ever drops on a Space's dot: the menu's way finds it in any Space.
            MoveOp::DropFolder(fid, Spot::Space(dst)) | MoveOp::MenuFolder(fid, dst) => self.move_folder_to_space(fid, dst),
            MoveOp::DropFolder(fid, at) => self.drop_folder(fid, at),
        }
    }

    /// The move before settled (moved, or its question answered either way): runs the moves
    /// that waited, in order, each asking its own pages, until one waits again.
    pub(crate) fn next_queued_move(&mut self, tx: &mut Tx) {
        while self.pending_move.is_none()
            && self.confirm.is_none()
            && let Some(op) = self.queued_moves.pop_front()
        {
            self.draining_moves = true;
            self.dispatch_move(op);
            self.draining_moves = false;
            tx.animated();
        }
    }

    /// The command that makes `id`'s page: in the private session's jar, or its space's.
    pub(crate) fn create_page_command(&self, id: TabId, url: String) -> Command {
        match self.b.tab_jar(id) {
            None if self.b.is_private(id) => Command::CreatePrivateTab { tab: id.0, url },
            jar => Command::CreateTab { tab: id.0, url, jar: jar.unwrap_or_default().0 },
        }
    }

    /// Makes `id`'s page (see [`State::create_page_command`]) and remembers its jar.
    pub(crate) fn create_page(&mut self, id: TabId, url: String) {
        if self.take_reopened_page(id) {
            return;
        }
        let cmd = self.create_page_command(id, url);
        if let Command::CreateTab { jar, .. } = &cmd {
            self.mirror_page_opens(*jar);
        }
        self.engine.send(cmd);
        self.created.insert(id);
        self.page_jars.insert(id, self.b.tab_jar(id));
        // A page made again where one was on screen (signed out, moved between jars) is a new,
        // hidden window: place the pages again even though the place did not change.
        if crate::sleep::in_view(self).contains(&Some(id)) {
            self.shown = None;
        }
    }

    /// The jar a page made outside [`State::create_page`] lives in (a promoted preview).
    pub(crate) fn note_page_jar(&mut self, id: TabId, jar: Option<JarId>) {
        self.page_jars.insert(id, jar);
        self.mirror_page_opens(jar.map_or(0, |j| j.0));
    }

    /// Lets go every page whose tab now belongs to a space with another jar, and makes the ones
    /// in view again at once, in their new jar. Call after tabs move between spaces (a drop, the
    /// bar's "Move tab to", an undo). Returns how many pages it reopened or let go.
    pub fn rehome_pages(&mut self) -> usize {
        let created = &self.created;
        self.page_jars.retain(|id, _| created.contains(id));
        let moved: Vec<TabId> = self.page_jars.iter().filter(|(id, jar)| self.b.tab(**id).is_some() && self.b.tab_jar(**id) != **jar).map(|(id, _)| *id).collect();
        for &id in &moved {
            self.page_jars.remove(&id);
            crate::sleep::let_page_go(self, id);
        }
        let view = crate::sleep::in_view(self);
        for id in view.into_iter().flatten().filter(|id| moved.contains(id)) {
            self.ensure_engine_tab(id);
            self.engine.send(Command::FocusPage(id.0));
        }
        moved.len()
    }

    /// A move's toast: "Moved to Work · reloaded with Work's logins" when a page was open (it
    /// reloads in the new space's jar), the plain note when none was (nothing reloaded).
    pub(crate) fn moved_note(&self, note: String, dst: SpaceId, reloaded: bool) -> String {
        match self.b.space(dst).filter(|s| !s.private && reloaded) {
            Some(s) => format!("{note} \u{b7} reloaded with {}", jar_owner(&s.name)),
            None => note,
        }
    }

    /// Tells Chromium to let `jar` go: its cookies now, its folder at the next start.
    pub(crate) fn let_jar_go(&mut self, jar: JarId) {
        self.release_held_in(jar);
        // Recorded first, in jars.json: only a jar recorded as let go is ever deleted, and a
        // crash before the session is saved still deletes it at the next start.
        self.jar_map.drop_jar(jar.0);
        self.write_jars_now();
        self.engine.send(Command::DropJar(jar.0));
    }

    /// jars.json with the spaces as they are now, written at once, on this thread (a drop, a
    /// reset of the original profile, a forgotten jar: before anything acts on it).
    pub(crate) fn write_jars_now(&mut self) {
        let (map, version) = self.next_jar_map();
        write_jar_map_at(&self.dir.join("Profile"), &map, version);
    }

    /// [`State::next_jar_map`] when the spaces' jars or names changed since it was last written;
    /// `None` (nothing to write) otherwise.
    pub(crate) fn changed_jar_map(&mut self) -> Option<(lointain_core::JarMap, u64)> {
        let now = self.jar_map.with_spaces_of(&self.b);
        if now == self.jar_map && self.jar_map_version > 0 {
            return None;
        }
        Some(self.next_jar_map())
    }

    /// The jar map with the spaces as they are now (a rename, a new space), and its version.
    pub(crate) fn next_jar_map(&mut self) -> (lointain_core::JarMap, u64) {
        self.jar_map = self.jar_map.with_spaces_of(&self.b);
        self.jar_map_version += 1;
        (self.jar_map.clone(), self.jar_map_version)
    }

    /// Forgets kept jars (no space uses them): recorded as let go, so their folders go at the
    /// next start. The jars still in use are left alone.
    pub fn forget_jars(&mut self, jars: &[u64]) -> usize {
        let kept: Vec<u64> = self.jar_map.kept.iter().map(|(_, j)| *j).filter(|j| jars.contains(j)).collect();
        if kept.is_empty() {
            return 0;
        }
        for &j in &kept {
            self.jar_map.drop_jar(j);
        }
        self.write_jars_now();
        for &j in &kept {
            self.engine.send(Command::DropJar(j));
        }
        let n = kept.len();
        self.notify_success(if n == 1 { "Forgot 1 unused set of logins: removed at the next start".to_string() } else { format!("Forgot {n} unused sets of logins: removed at the next start") });
        n
    }

    /// Signs `space` out of everything: it gets a new, empty jar, its pages are let go (the
    /// ones in view open again at once in the new jar), and the old jar is dropped. Other
    /// spaces keep their logins. False for the private space.
    pub fn clear_space_logins(&mut self, space: SpaceId) -> bool {
        let Ok((old, new)) = self.b.renew_jar(space) else { return false };
        self.rehome_pages();
        if old == new {
            // The original profile stays this space's: its passwords and autofill go at the next
            // start, recorded in jars.json before anything acts (a crash before the save still
            // wipes, and the start that wipes marks it done before Chromium runs), and only its
            // cookies go now (not recorded as let go, which would delete later sign-ins again).
            self.release_held_in(old);
            self.jar_map.wipe_original = true;
            self.write_jars_now();
            self.engine.send(Command::DropJar(old.0));
        } else {
            // Its cookies go now, its folder at the next start.
            self.let_jar_go(old);
            crate::migrate::jar_renewed(&self.dir, old, new);
        }
        if old == new {
            // The original profile stays this space's (its extensions live there): its pages
            // reload signed out now, and the rest of its site data goes at the next start.
            let pages: Vec<TabId> = self.created.iter().copied().filter(|t| self.b.tab(*t).is_some_and(|t| t.space == space)).collect();
            for t in pages {
                self.engine.send(Command::Reload(t.0));
            }
        }
        let name = self.b.space(space).map(|s| s.name.clone()).unwrap_or_default();
        self.notify_success(format!("Reset {name}: signed out of every site"));
        self.dirty = true;
        true
    }
}

/// Where `Profile/jars.json` is: which jar each space and archive has, written before every
/// start (see `Browser::adopt_jar_map`).
fn jar_map_file(profile: &std::path::Path) -> std::path::PathBuf {
    profile.join("jars.json")
}

/// The jar map the last start wrote (empty when there is none or it cannot be read).
pub fn read_jar_map(profile: &std::path::Path) -> lointain_core::JarMap {
    std::fs::read(jar_map_file(profile)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// At start, before Chromium: writes `map` (each space's jar, before any copy or removal), tidies
/// the jar folders as it says (the dropped jars, the first space's pending wipe, the upgrade's
/// copies in `seed`), and records right away that the drops and the wipe are done, so a start
/// cut short after this never repeats them (a wipe repeated after a crash would take passwords
/// saved since). The original profile, once dropped, stays `original_gone` for good.
pub fn tidy_jars_before_chromium(lock: &JarsLock, profile: &std::path::Path, map: &mut lointain_core::JarMap, seed: Vec<u64>) {
    write_jar_map_locked(lock, profile, map);
    lointain_engine::tidy_jars(profile, &lointain_engine::Jars { dropped: map.dropped.clone(), seed, wipe_original: map.wipe_original });
    let on_disk = lointain_engine::jars_on_disk(profile);
    map.dropped.retain(|j| *j != 0 && on_disk.contains(j));
    map.wipe_original = false;
    write_jar_map_locked(lock, profile, map);
}

/// The lock on jars.json (`Profile/jars.json.lock`, an exclusive `flock`): every writer takes it,
/// the app and `lointain spaces jars forget` alike, so a read-modify-write never races another.
/// Released when dropped.
pub struct JarsLock(#[allow(dead_code)] Option<std::fs::File>);

/// Takes the lock on jars.json, waiting for another holder (the app's start, the CLI) to let go.
pub fn lock_jars(profile: &std::path::Path) -> JarsLock {
    let _ = std::fs::create_dir_all(profile);
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(profile.join("jars.json.lock")).ok();
    JarsLock(file.filter(|f| f.lock().is_ok()))
}

/// `lointain spaces jars forget <jar>` while the app is not running: records the kept jar as let
/// go in jars.json, under the lock (an app that starts meanwhile waits, then reads it).
pub fn forget_jar_offline(profile: &std::path::Path, jar: u64) -> Result<(), String> {
    let lock = lock_jars(profile);
    let mut map = read_jar_map(profile);
    if !map.kept.iter().any(|(_, j)| *j == jar) {
        return Err(format!("jar {jar} is not kept: a Space uses it, or there is no such jar (see lointain spaces jars)"));
    }
    map.drop_jar(jar);
    write_jar_map_locked(&lock, profile, &map);
    Ok(())
}

/// The version of the jar map last written to each profile folder, by [`write_jar_map_at`].
static WRITTEN: std::sync::Mutex<Option<std::collections::HashMap<std::path::PathBuf, u64>>> = std::sync::Mutex::new(None);

/// Writes the jar map as of `version` (the app's count of changes to it), unless a newer one was
/// written already: the save thread may still hold an older snapshot when a drop is written at
/// once from the UI thread, and must never put it back over the drop.
pub fn write_jar_map_at(profile: &std::path::Path, map: &lointain_core::JarMap, version: u64) {
    let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    let last = written.get_or_insert_with(Default::default).entry(profile.to_path_buf()).or_insert(0);
    if version < *last {
        return;
    }
    let lock = lock_jars(profile);
    // A drop recorded on disk by someone else (`lointain spaces jars forget` while this app was
    // starting) is never undone by this app's copy of the map.
    let mut map = map.clone();
    for j in read_jar_map(profile).dropped {
        if !map.dropped.contains(&j) && map.kept.iter().any(|(_, k)| *k == j) {
            map.drop_jar(j);
        }
    }
    write_jar_map_locked(&lock, profile, &map);
    *last = version;
}

/// Writes the jar map, under the lock (see [`JarsLock`]).
pub fn write_jar_map(profile: &std::path::Path, map: &lointain_core::JarMap) {
    let lock = lock_jars(profile);
    write_jar_map_locked(&lock, profile, map);
}

/// Writes the jar map, through a file beside it, so a start cut short never leaves half of it;
/// the caller holds the lock.
pub fn write_jar_map_locked(_lock: &JarsLock, profile: &std::path::Path, map: &lointain_core::JarMap) {
    let _ = std::fs::create_dir_all(profile);
    let tmp = profile.join("jars.json.tmp");
    if let Ok(text) = serde_json::to_vec_pretty(map)
        && std::fs::write(&tmp, text).is_ok()
    {
        let _ = std::fs::rename(&tmp, jar_map_file(profile));
    }
}

/// "Work's logins", for a toast or a line under a space's name.
pub fn jar_owner(space: &str) -> String {
    format!("{space}\u{2019}s logins")
}

/// The quiet line that says a Space keeps its own logins, in its menu.
pub fn jar_line(space: &str) -> String {
    format!("{space} keeps its own cookies and site data. Other Spaces sign in on their own.")
}

/// The logins of a Space, in its menu: "Logins", a "Reset…" button, which lists what goes and asks
/// before it resets them, and the quiet line that says they are this Space's alone. `lit`: the keys
/// are on it.
pub fn logins_group(l: &Look, c: &lointain_ui::menu::Colors, sp: &Space, lit: bool) -> El {
    let space = sp.id;
    let mut reset = Button::new(l, "Reset…")
        .small()
        .press(move |s: &mut State, tx: &mut rune::Tx| s.run_tab_menu_action(crate::tab_menu::Action::ResetLogins(space), tx))
        .label(format!("Reset {}’s logins and site data", sp.name))
        .key("space-logins-reset");
    if lit {
        reset = reset.outline(2.0, 2.0, l.primary);
    }
    let head = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(icon(&icons::COOKIE, 15.0).color(c.muted).shrink_by(0.0))
        .child(text("Logins").font(l.font(Text::Detail, 450.0)).color(c.ink).truncate().grow(1.0).min_w(0.0))
        .child(reset);
    col()
        .key("space-logins")
        .w_full()
        .gap(5.0)
        .child(head)
        .child(text(jar_line(&sp.name)).key("space-logins-line").font(l.font(Text::Note, 450.0).lh(l.tall(15.0))).color(c.muted).wrap().w_full())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_toast_names_the_logins_of_the_space_it_went_to() {
        let mut s = State::demo();
        let work = s.b.new_space("Work");
        assert_eq!(s.moved_note("Moved to Work".into(), work, true), "Moved to Work \u{b7} reloaded with Work\u{2019}s logins");
        assert_eq!(s.moved_note("Moved to Work".into(), work, false), "Moved to Work", "no page was open: nothing reloaded");
        let (p, _) = s.b.open_private("Private");
        assert_eq!(s.moved_note("Moved".into(), p, true), "Moved", "the private space has no jar of its own to name");
    }

    /// The map written before a start is what the next start reads back; a broken file reads
    /// as no map (every space then starts empty rather than in a guessed jar).
    #[test]
    fn the_jar_map_round_trips_through_its_file() {
        let dir = std::env::temp_dir().join(format!("lointain-jar-map-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut b = lointain_core::Browser::first_run(&["Personal".into(), "Work".into()]);
        b.new_space("Bank");
        write_jar_map(&dir, &b.jar_map());
        assert_eq!(read_jar_map(&dir), b.jar_map());
        std::fs::write(dir.join("jars.json"), "{ not json").unwrap();
        assert_eq!(read_jar_map(&dir), lointain_core::JarMap::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Outside the Space on the original profile an extension from the Web Store is offered once
    /// it is there and on (`ext_mirror`), one from a config folder always.
    #[test]
    fn a_web_store_extension_is_offered_in_the_spaces_that_have_it() {
        let mut s = State::demo();
        let ext = |id: &str| crate::extensions::Extension { id: id.into(), name: id.into(), page: Some("popup.html".into()), popup: true, icon: None };
        s.extensions = vec![ext("fromconfig"), ext("fromstore")];
        s.everywhere_extensions = Some(["fromconfig".to_string()].into_iter().collect());
        let first = s.b.spaces.iter().find(|sp| sp.jar == JarId::ORIGINAL).map(|sp| sp.id).unwrap();
        let _ = s.b.switch_space(first);
        assert!(s.extensions.iter().all(|e| crate::extensions::runs_here(&s, e)));
        let other = s.b.new_space("Work 2");
        let _ = s.b.switch_space(other);
        let here: Vec<&str> = s.extensions.iter().filter(|e| crate::extensions::runs_here(&s, e)).map(|e| e.id.as_str()).collect();
        assert_eq!(here, vec!["fromconfig"]);
    }

    fn profile(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("lointain-app-jars-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Default")).unwrap();
        d
    }

    /// Review of 9fc7708, finding 5: the first space's reset is recorded in jars.json before it
    /// acts, the start that wipes marks it done before Chromium runs, and a start after a crash
    /// does not wipe again (passwords saved after the wipe stay).
    #[test]
    fn the_first_spaces_reset_wipes_once_even_across_a_crash() {
        let p = profile("wipe");
        std::fs::write(p.join("Default/Login Data"), "old passwords").unwrap();
        let mut map = lointain_core::JarMap { wipe_original: true, ..Default::default() };
        tidy_jars_before_chromium(&lock_jars(&p), &p, &mut map, vec![]);
        assert!(!p.join("Default/Login Data").exists(), "wiped");
        assert!(!read_jar_map(&p).wipe_original, "and recorded as done before Chromium runs");
        // Chromium saves a password; then a crash, and a start from what is on disk.
        std::fs::write(p.join("Default/Login Data"), "saved after the reset").unwrap();
        let mut again = read_jar_map(&p);
        tidy_jars_before_chromium(&lock_jars(&p), &p, &mut again, vec![]);
        assert!(p.join("Default/Login Data").exists(), "never wiped twice");
        let _ = std::fs::remove_dir_all(p);
    }

    /// Finding 2: a dropped original profile has its site logins removed once and stays let go
    /// for good, start after start.
    #[test]
    fn a_dropped_original_profile_stays_let_go() {
        let p = profile("gone");
        let mut map = lointain_core::JarMap::default();
        map.drop_jar(0);
        std::fs::write(p.join("Default/Login Data"), "Personal's passwords").unwrap();
        tidy_jars_before_chromium(&lock_jars(&p), &p, &mut map, vec![]);
        assert!(!p.join("Default/Login Data").exists());
        let on_disk = read_jar_map(&p);
        assert!(on_disk.original_gone && on_disk.dropped.is_empty(), "{on_disk:?}");
        let _ = std::fs::remove_dir_all(p);
    }

    /// Finding 1: an older snapshot (still in the save thread) is never written over a newer
    /// one (a drop written at once).
    #[test]
    fn an_older_jar_map_never_overwrites_a_newer_one() {
        let p = profile("versions");
        let newer = lointain_core::JarMap { dropped: vec![3], ..Default::default() };
        write_jar_map_at(&p, &newer, 5);
        write_jar_map_at(&p, &lointain_core::JarMap::default(), 4);
        assert_eq!(read_jar_map(&p).dropped, vec![3]);
        let _ = std::fs::remove_dir_all(p);
    }

    /// A dropped jar renamed aside for background deletion disappears from `jars_on_disk` and
    /// `jars.json` immediately under the lock, and a kept jar can still be forgotten offline.
    #[test]
    fn a_dropped_jar_clears_from_jars_json_immediately_and_keeps_offline_forget_working() {
        let p = profile("bg-drop");
        std::fs::create_dir_all(p.join("Jar-2/Cache")).unwrap();
        std::fs::write(p.join("Jar-2/Cache/blob"), "data").unwrap();
        std::fs::create_dir_all(p.join("Jar-3")).unwrap();
        let mut map = lointain_core::JarMap { kept: vec![("Side".into(), 3)], dropped: vec![2], ..Default::default() };
        let lock = lock_jars(&p);
        tidy_jars_before_chromium(&lock, &p, &mut map, vec![]);
        drop(lock);
        assert!(!p.join("Jar-2").exists());
        assert_eq!(lointain_engine::jars_on_disk(&p), vec![3]);
        assert!(read_jar_map(&p).dropped.is_empty());
        assert!(forget_jar_offline(&p, 3).is_ok());
        assert_eq!(read_jar_map(&p).dropped, vec![3]);
        let _ = std::fs::remove_dir_all(p);
    }

    /// Targeted review of 78a4d93, finding 1: the save thread keeps only the last message of a
    /// burst, so a jars.json write followed within its 500 ms nap by a plain save was lost, and
    /// never written again (the app counted it as written). A rename, a new Space, then any
    /// change: jars.json must say Bank, both right after and after a later save.
    #[test]
    fn a_jar_write_followed_by_a_plain_save_is_not_lost() {
        let dir = std::env::temp_dir().join(format!("lointain-coalesce-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Profile")).unwrap();
        let mut s = State::demo();
        s.dir = dir.clone();
        s.saver = Some(crate::files::Saver::new(&dir));
        // A save goes out at once; the save thread then naps 500 ms.
        s.dirty = true;
        s.save_session();
        std::thread::sleep(std::time::Duration::from_millis(150));
        let work = s.b.spaces.iter().filter(|x| !x.private).nth(1).unwrap().id;
        s.b.rename_space(work, "Bank").unwrap();
        s.b.new_space("Work");
        s.dirty = true;
        s.save_session();
        // Any other change before the thread wakes: a plain save.
        s.dirty = true;
        s.save_session();
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let on_disk = read_jar_map(&dir.join("Profile"));
        s.dirty = true;
        s.save_session();
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let later = read_jar_map(&dir.join("Profile"));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(on_disk.spaces.iter().any(|(n, _)| n == "Bank"), "after the burst: {on_disk:?}");
        assert!(later.spaces.iter().any(|(n, _)| n == "Bank"), "after a later save: {later:?}");
    }

    /// Targeted review of 78a4d93, finding 3: an offline forget waits for whoever holds the
    /// jars.json lock (an app starting up), and an app's later write never puts the jar back.
    #[test]
    fn an_offline_forget_waits_for_the_lock_and_is_never_undone() {
        let p = profile("forget-lock");
        let kept = lointain_core::JarMap { kept: vec![("Side".into(), 4)], ..Default::default() };
        write_jar_map(&p, &kept);
        // Someone holds the lock for 300 ms (the app reading and settling jars.json at start).
        let held = lock_jars(&p);
        let q = p.clone();
        let t = std::thread::spawn(move || {
            let start = std::time::Instant::now();
            let r = forget_jar_offline(&q, 4);
            (r, start.elapsed())
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(held);
        let (r, took) = t.join().unwrap();
        assert!(r.is_ok());
        assert!(took >= std::time::Duration::from_millis(250), "it waited for the lock: {took:?}");
        assert_eq!(read_jar_map(&p).dropped, vec![4]);
        // The app, whose copy still keeps jar 4, writes its map: the forget stays.
        write_jar_map_at(&p, &kept, 1);
        let after = read_jar_map(&p);
        assert!(after.dropped.contains(&4) && !after.kept.iter().any(|(_, j)| *j == 4), "{after:?}");
        assert!(forget_jar_offline(&p, 4).is_err(), "no longer kept");
        let _ = std::fs::remove_dir_all(p);
    }

    /// Finding 3: a socket file a crash left behind is not taken for a running app (the CLI then
    /// forgets offline); a listening one is.
    #[test]
    fn only_a_listening_socket_counts_as_a_running_app() {
        let p = profile("socket");
        let stale = p.join("stale.sock");
        drop(std::os::unix::net::UnixListener::bind(&stale).unwrap());
        assert!(stale.exists() && !crate::cli::app_listening(&stale), "the file is there, nobody listens");
        let live = p.join("live.sock");
        let _l = std::os::unix::net::UnixListener::bind(&live).unwrap();
        assert!(crate::cli::app_listening(&live));
        let _ = std::fs::remove_dir_all(p);
    }
}
