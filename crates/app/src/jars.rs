//! Each space's cookie jar, on the app's side: which jar a page is made in, reopening a page
//! whose tab moved to a space with another jar, and letting a jar go (a space deleted, or its
//! logins cleared). The jars themselves are in `lointain_core::model::jars` (which space has
//! which) and `lointain_engine::jars` (their folders); Chromium makes one profile per jar.
//!
//! A page cannot change jars while it lives, so a tab moved to another space has its page let
//! go (as a sleeping tab's is) and made again in the new jar when it is next in view. The move's
//! toast says so: "Moved to Work, with Work's logins".

use lointain_core::{JarId, SpaceId, TabId};
use lointain_engine::Command;

use crate::state::State;

impl State {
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

    /// A move's toast: "Moved to Work, with Work's logins" for a normal space (each has its own
    /// jar), the plain note for anything else.
    pub(crate) fn moved_note(&self, note: String, dst: SpaceId) -> String {
        match self.b.space(dst).filter(|s| !s.private) {
            Some(s) => format!("{note}, with {}", jar_owner(&s.name)),
            None => note,
        }
    }

    /// Tells Chromium to let `jar` go: its cookies now, its folder at the next start.
    pub(crate) fn let_jar_go(&mut self, jar: JarId) {
        self.engine.send(Command::DropJar(jar.0));
    }

    /// Signs `space` out of everything: it gets a new, empty jar, its pages are let go (the
    /// ones in view open again at once in the new jar), and the old jar is dropped. Other
    /// spaces keep their logins. False for the private space.
    pub fn clear_space_logins(&mut self, space: SpaceId) -> bool {
        let Ok((old, _)) = self.b.renew_jar(space) else { return false };
        self.rehome_pages();
        self.let_jar_go(old);
        let name = self.b.space(space).map(|s| s.name.clone()).unwrap_or_default();
        self.notify_success(format!("Signed out of every site in {name}"));
        self.dirty = true;
        true
    }
}

/// "Work's logins", for a toast or a line under a space's name.
pub fn jar_owner(space: &str) -> String {
    format!("{space}\u{2019}s logins")
}

/// The quiet line that says a space keeps its own logins (the space panel, Settings).
pub fn jar_line(space: &str) -> String {
    format!("Own logins and cookies: signing in here never signs you in to another space. ({})", jar_owner(space))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_toast_names_the_logins_of_the_space_it_went_to() {
        let mut s = State::demo();
        let work = s.b.new_space("Work");
        assert_eq!(s.moved_note("Moved to Work".into(), work), "Moved to Work, with Work\u{2019}s logins");
        let (p, _) = s.b.open_private("Private");
        assert_eq!(s.moved_note("Moved".into(), p), "Moved", "the private space has no jar of its own to name");
    }
}
