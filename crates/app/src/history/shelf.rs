//! The Shelf view of the History tab: the folders and Spaces let go, by the day they left, newest
//! first. A press on one brings it back whole, as a press on a page opens it; its bin asks, then
//! deletes it for good. Closed tabs are not here, for their pages are under Pages: they come back
//! with ⇧⌘T and from the shelf in the command bar, which has everything (`crate::shelf`).

use crate::look::Text;
use lointain_core::shelf::{ShelfId, Shelved};
use lointain_ui::button::{Button, IconButton};
use lointain_ui::card::EmptyState;
use lointain_ui::inputs::Segmented;
use lointain_ui::labels::Dot;
use rune::{Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, icon, row, text};

use super::view::{Fit, ROW_H, SPACE_W, row_colours};
use super::{SEARCH_KEY, ensure_history_active};
use crate::icons;
use crate::look::{Look, color};
use crate::state::State;

/// Element key of the Shelf view's list.
pub const SHELF_KEY: &str = "history-shelf";

impl State {
    /// What the Shelf view lists: found as in the bar, but always by when it left.
    pub fn history_shelf(&self) -> Vec<Shelved> {
        let mut items = self.shelved(&self.history_ui.search.text);
        items.retain(|it| !matches!(it.id, ShelfId::Tab(_)));
        items.sort_by_key(|it| std::cmp::Reverse(it.left));
        items
    }

    /// The Shelf view is on screen.
    pub(crate) fn on_history_shelf(&self) -> bool {
        self.history_ui.on_shelf && self.history_active()
    }

    /// Shows the shelf, or the pages visited.
    pub fn show_history_shelf(&mut self, on: bool) {
        let ui = &mut self.history_ui;
        if ui.on_shelf != on {
            ui.on_shelf = on;
            ui.filters = None;
            ui.context = None;
            ui.select_mode(false);
            if !on {
                // Their list was away: back to where it was.
                self.queue_history_scroll_restore();
            }
        }
    }
}

/// The element key of a row.
pub fn row_key(id: ShelfId) -> String {
    match id {
        ShelfId::Space(a) => format!("history-shelf-space-{}", a.0),
        ShelfId::Folder(a) => format!("history-shelf-folder-{}", a.0),
        ShelfId::Tab(n) => format!("history-shelf-tab-{n}"),
    }
}

/// Pages, or the shelf.
pub(super) fn switch(s: &State, l: &Look) -> El {
    Segmented::new(l, "history-view")
        .options([("pages", "Pages"), ("shelf", "Shelf")])
        .current(if s.history_ui.on_shelf { "shelf" } else { "pages" })
        .pick(|s: &mut State, view, tx: &mut Tx| {
            ensure_history_active(s);
            s.show_history_shelf(view == "shelf");
            tx.animated();
        })
}

fn bring_back(s: &mut State, id: ShelfId, tx: &mut Tx) {
    ensure_history_active(s);
    if tx.by_keys() {
        tx.focus_when_shown(beside(s, id), true);
    }
    s.restore_from_shelf(id);
    tx.animated();
}

fn ask_delete(s: &mut State, id: ShelfId, tx: &mut Tx) {
    ensure_history_active(s);
    s.open_delete_shelved_popup(id, None, Some(row_key(id)), tx);
}

/// The key of the row that takes the place of `id`'s once that is gone, or the search field's.
pub(crate) fn beside(s: &State, id: ShelfId) -> String {
    let items = s.history_shelf();
    let at = items.iter().position(|it| it.id == id);
    let next = at.and_then(|i| items.get(i + 1).or_else(|| items.get(i.checked_sub(1)?)));
    next.map_or(SEARCH_KEY.to_string(), |it| row_key(it.id))
}

/// Up and Down go to the next row, Delete asks to delete the one that has the focus.
pub(super) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if lointain_ui::behaviour::is_chord(ev) || ev.mods.shift {
        return false;
    }
    let Some(on) = s.history_ui.focused_row.clone() else { return false };
    let items = s.history_shelf();
    let Some(at) = items.iter().position(|it| row_key(it.id) == on) else { return false };
    let to = match ev.key {
        Key::Down => items.get(at + 1),
        Key::Up => at.checked_sub(1).and_then(|i| items.get(i)),
        // Only where the person sees the focus is, as on a page's row.
        Key::Delete | Key::Backspace if tx.focus_visible() => {
            ask_delete(s, items[at].id, tx);
            return true;
        }
        _ => return false,
    };
    if let Some(it) = to {
        tx.scroll_into_view(row_key(it.id));
        tx.focus_when_shown(row_key(it.id), true);
        tx.instant();
    }
    true
}

/// A Space's dot in its colour, or a folder in its own.
fn mark(s: &State, l: &Look, id: ShelfId) -> El {
    let of = match id {
        ShelfId::Space(a) => Dot::new(l, s.b.archived_space(a).map_or(l.muted_foreground, |x| color(x.color(&s.theme)))).size(11.0).view(),
        _ => {
            use lointain_core::SpaceColor::{Own, Palette};
            let entry = s.b.archived_folders.iter().find(|x| ShelfId::Folder(x.id) == id);
            let own = entry.and_then(|x| x.folder.color.as_ref()).map(|c| match c {
                Own(hex) => color(hex),
                Palette(i) => color(s.theme.space_color(*i)),
            });
            icon(&icons::FOLDER_CLOSED, 18.0).color(own.unwrap_or(row_colours(l).0))
        }
    };
    row().key("icon").size(20.0, 20.0).center().shrink_by(0.0).child(of)
}

fn quiet(l: &Look, words: impl Into<String>) -> El {
    text(words.into()).font(l.font(Text::Detail, 400.0)).color(row_colours(l).0).truncate().shrink()
}

/// One folder or Space: when it left, its name and what is in it, and the Space it came from.
fn line(s: &State, l: &Look, it: &Shelved, when: Option<String>, fit: Fit) -> El {
    let (id, key) = (it.id, row_key(it.id));
    let lit = s.history_ui.hovered_row.as_deref() == Some(key.as_str());
    let focused = s.history_ui.focused_row.as_deref() == Some(key.as_str());
    let what = if matches!(id, ShelfId::Space(_)) { "Space" } else { "folder" };
    let mut inside: Vec<String> = it.waiting.map(String::from).into_iter().collect();
    inside.extend(it.found.iter().map(|f| format!("has “{f}”")));
    inside.push(it.holds.clone());
    let inside = inside.join(" · ");
    let mut said = format!("Bring back the {what} {}, {inside}", it.name);
    if let Some(from) = &it.from {
        said += &format!(", from {from}");
    }
    let (enter, leave, focus) = (key.clone(), key.clone(), key.clone());
    let mut r = row()
        .key(key)
        .role("button")
        .label(said)
        .focusable(true)
        .press_on_return()
        .w_full()
        .min_w(0.0)
        .h(l.tall(ROW_H))
        .px(5.0)
        .gap(if fit.compact { 5.0 } else { 7.0 })
        .center_y()
        .radius(8.0)
        .cursor(Cursor::Pointer)
        .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
            if inside {
                s.history_ui.hovered_row = Some(enter.clone());
            } else if s.history_ui.hovered_row.as_deref() == Some(leave.as_str()) {
                s.history_ui.hovered_row = None;
            }
            tx.instant();
        })
        .on_focus_within_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
            if inside {
                s.history_ui.focused_row = Some(focus.clone());
            } else if s.history_ui.focused_row.as_deref() == Some(focus.as_str()) {
                s.history_ui.focused_row = None;
            }
        })
        .on_press(move |s: &mut State, tx: &mut Tx| bring_back(s, id, tx));
    let (_, pointed) = row_colours(l);
    r = if lit { r.fill(pointed) } else { r.hover_fill(pointed) };
    if !fit.narrow {
        let when = text(when.unwrap_or_default()).font(l.font(Text::Detail, 450.0)).color(row_colours(l).0);
        r = r.child(row().key("time").w(l.tall(43.0)).pr(5.0).center_y().justify_end().shrink_by(0.0).child(when));
    }
    let name = text(it.name.clone()).font(l.font(Text::Body, 520.0)).color(l.foreground).truncate().shrink_by(0.01);
    r = r.child(mark(s, l, id)).child(row().key("title").grow(1.0).min_w(0.0).gap(9.0).center_y().child(name).child(quiet(l, inside)));
    if fit.space > 0.0 {
        let mut from = row().key("space").w(fit.space).shrink_by(0.0).gap(7.0).center_y();
        if let Some(sp) = it.space.and_then(|id| s.b.space(id)) {
            from = from.child(Dot::new(l, l.space_of(sp)).view());
        }
        if fit.space >= l.tall(SPACE_W) {
            from = from.children(it.from.as_ref().map(|name| quiet(l, name.clone())));
        }
        r = r.child(from);
    }
    let bin = IconButton::new(l, &icons::TRASH, format!("Delete {} permanently", it.name)).danger();
    let bin = bin.press(move |s: &mut State, tx: &mut Tx| ask_delete(s, id, tx));
    r.child(bin.key(format!("history-shelf-delete-{}", row_key(id))).focusable(false).opacity(if lit || focused { 1.0 } else { 0.0 }))
}

fn nothing(s: &State, l: &Look) -> El {
    let empty = if s.b.in_private() {
        EmptyState::new(l, "The shelf is outside private browsing").icon(&icons::ARCHIVE).words("What you close here leaves nothing behind.")
    } else if !s.history_ui.search.text.trim().is_empty() {
        let clear = Button::new(l, "Clear search").press(|s: &mut State, tx: &mut Tx| {
            s.history_ui.search = TextEdit::new("");
            s.history_ui.on_filter_changed();
            tx.animated();
        });
        EmptyState::new(l, "Nothing on the shelf matches").icon(&icons::SEARCH).actions([clear.key("history-clear-search")])
    } else {
        EmptyState::new(l, "The shelf is empty").icon(&icons::ARCHIVE).words("Folders and Spaces you let go of wait here.")
    };
    empty.view().key("history-shelf-empty").pt(88.0).pb(40.0).px(24.0)
}

/// The view under the header.
pub(super) fn view(s: &State, l: &Look, fit: Fit) -> El {
    let items = s.history_shelf();
    let mut list = col().w_full().min_w(0.0).px(if fit.compact { 8.0 } else { 20.0 }).pb(16.0);
    if items.is_empty() {
        list = nothing(s, l);
    }
    let clock = s.history_ui.fixed_clock;
    let (_, today) = super::now_and_today(clock);
    let mut before = None;
    for it in &items {
        let left = super::resolve_timestamp(it.left, clock);
        let day = left.map(|t| t.date);
        if before.replace(day) != Some(day) {
            let words = day.map_or("Earlier".into(), |d| d.day_heading(today));
            list = list.child(
                row().w_full().h(l.tall(38.0)).pt(14.0).pb(8.0).px(4.0).center_y().child(
                    text(words).font(l.font(if fit.compact { Text::Detail } else { Text::Body }, 620.0).tracking(-0.2)).color(l.foreground).truncate(),
                ),
            );
        }
        list = list.child(line(s, l, it, left.map(|t| t.time_hhmm()), fit));
    }
    col().key(SHELF_KEY).w_full().min_w(0.0).grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(list)
}
