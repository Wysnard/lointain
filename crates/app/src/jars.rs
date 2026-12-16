//! Each space's cookie jar, on the app's side: which jar a page is made in, reopening a page
//! whose tab moved to a space with another jar, and letting a jar go (a space deleted, or its
//! logins cleared). The jars themselves are in `lointain_core::model::jars` (which space has
//! which) and `lointain_engine::jars` (their folders); Chromium makes one profile per jar.
//!
//! A page cannot change jars while it lives, so a tab moved to another space has its page let
//! go (as a sleeping tab's is) and made again in the new jar when it is next in view. The move's
//! toast says so: "Moved to Work, with Work's logins".

use lointain_core::{JarId, Space, SpaceId, TabId};
use lointain_engine::Command;
use rune::{Cursor, El, col, icon, row, text};

use crate::icons;
use crate::look::Look;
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
        self.notify_success(format!("Reset {name}: signed out of every site"));
        self.dirty = true;
        true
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
}
