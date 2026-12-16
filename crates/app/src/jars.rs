//! Each space's cookie jar, on the app's side: which jar a page is made in, reopening a page
//! whose tab moved to a space with another jar, and letting a jar go (a space deleted, or its
//! logins cleared). The jars themselves are in `lointain_core::model::jars` (which space has
//! which) and `lointain_engine::jars` (their folders); Chromium makes one profile per jar.
//!
//! A page cannot change jars while it lives, so a tab moved to another space has its page let
//! go (as a sleeping tab's is) and made again in the new jar when it is next in view. The move's
//! toast says so: "Moved to Work · reloaded with Work's logins".

use lointain_core::{FolderId, JarId, Space, SpaceId, TabId};
use lointain_engine::{Command, TabKey};
use rune::{Cursor, El, Tx, col, icon, row, text};

use crate::drag::Spot;
use crate::icons;
use crate::look::Look;
use crate::state::State;

/// A move between Spaces, kept while its pages are asked whether they are busy, and run again
/// once they answered (or the person confirmed). Each names the entry point it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveOp {
    /// A tab dropped in the sidebar (on a Space dot, or in another Space's list), or the bar's
    /// "Move tab to <Space>".
    Drop(TabId, Spot),
    /// The tab menu's Move to Space.
    Menu(TabId, SpaceId),
    /// The selected tabs, from the selection's action bar.
    Selected(SpaceId),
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
        let dst_jar = self.b.space_jar(dst);
        let pages: Vec<TabId> = tabs.iter().copied().filter(|t| self.created.contains(t) && self.page_jars.get(t).is_some_and(|j| *j != dst_jar)).collect();
        if pages.is_empty() {
            return false;
        }
        if self.pending_move.is_some() {
            // One question at a time: this move waits its turn and runs once the first settles.
            self.queued_moves.push_back(op);
            return true;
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
        let Some(p) = self.pending_move.as_mut() else { return false };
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
            MoveOp::Drop(tab, at) => self.drop_tab(tab, at),
            MoveOp::Menu(tab, dst) => self.move_tab_to_space_by_id(tab, dst),
            MoveOp::Selected(dst) => self.move_selected_tabs_to_space(dst),
            MoveOp::DropFolder(fid, at) => self.drop_folder(fid, at),
            MoveOp::MenuFolder(fid, dst) => self.move_folder_to_space(fid, dst),
        }
    }

    /// The move before settled (moved, or its question answered either way): runs the moves
    /// that waited, in order, each asking its own pages, until one waits again.
    pub(crate) fn next_queued_move(&mut self, tx: &mut Tx) {
        while self.pending_move.is_none()
            && self.confirm.is_none()
            && let Some(op) = self.queued_moves.pop_front()
        {
            self.dispatch_move(op);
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
        let cmd = self.create_page_command(id, url);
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
        // Recorded first, in jars.json: only a jar recorded as let go is ever deleted, and a
        // crash before the session is saved still deletes it at the next start.
        let profile = self.dir.join("Profile");
        let mut map = read_jar_map(&profile);
        map.drop_jar(jar.0);
        write_jar_map(&profile, &map);
        self.engine.send(Command::DropJar(jar.0));
    }

    /// Signs `space` out of everything: it gets a new, empty jar, its pages are let go (the
    /// ones in view open again at once in the new jar), and the old jar is dropped. Other
    /// spaces keep their logins. False for the private space.
    pub fn clear_space_logins(&mut self, space: SpaceId) -> bool {
        let Ok((old, new)) = self.b.renew_jar(space) else { return false };
        self.rehome_pages();
        if old == new {
            // The original profile stays this space's: only its cookies go now (not recorded as
            // let go, which would delete its logins again at the next start).
            self.engine.send(Command::DropJar(old.0));
        } else {
            // Its cookies go now, its folder at the next start.
            self.let_jar_go(old);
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

/// Writes the jar map, through a file beside it, so a start cut short never leaves half of it.
pub fn write_jar_map(profile: &std::path::Path, map: &lointain_core::JarMap) {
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

/// The quiet line that says a Space keeps its own logins (the Space panel).
pub fn jar_line(space: &str) -> String {
    format!("{space} keeps its own cookies and site data. Other Spaces sign in on their own.")
}

/// The Space panel's logins group: "Logins", the quiet line naming the Space, and a "Reset…"
/// button, which lists what goes and asks before it resets the Space's logins and site data.
pub fn logins_group(l: &Look, sp: &Space) -> El {
    let space = sp.id;
    let sign_out = row()
        .key("appearance-sign-out")
        .role("button")
        .label(format!("Reset {}\u{2019}s logins and site data", sp.name))
        .focusable(true)
        .press_on_return()
        .h(22.0)
        .px(7.0)
        .center_y()
        .radius(6.0)
        .fill(l.ink.alpha(0.045))
        .hover_fill(l.ink.alpha(0.09))
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            // The panel closes under the dialog: the keys go back to the button that opens it.
            s.open_sign_out_space_popup(space, Some("appearance-button".into()), tx);
        })
        .child(text("Reset\u{2026}").font(l.font(11.5, 540.0)).color(l.ink));
    let head = row()
        .key("appearance-logins-head")
        .w_full()
        .px(2.0)
        .gap(6.0)
        .center_y()
        .child(icon(&icons::COOKIE, 13.0).color(l.muted).shrink_by(0.0))
        .child(text("Logins").key("appearance-logins").font(l.font(12.5, 580.0).tracking(-0.015 * 12.5)).color(l.ink).truncate().grow(1.0).min_w(0.0))
        .child(sign_out);
    col()
        .key("appearance-logins-group")
        .w_full()
        .gap(5.0)
        .child(head)
        .child(text(jar_line(&sp.name)).key("appearance-logins-line").font(l.font(10.5, 450.0).lh(14.0)).color(l.muted).wrap().w_full().px(2.0))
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

    /// Outside the Space on the original profile only extensions from config folders are
    /// offered: one from the Web Store is installed in the original profile alone.
    #[test]
    fn a_web_store_extension_is_offered_only_in_the_original_profiles_space() {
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
}
