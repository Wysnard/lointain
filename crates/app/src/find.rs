//! Find in page (⌘F): a small pill at the top right of the page, drawn in the command bar's
//! overlay window with no scrim, so the page and its highlights stay in view. Chromium does the
//! finding and reports "n of m" back.
//!
//! Cut (tested): delete this file; in lib.rs drop `pub mod find;`, the `find::poll` line and
//! the "find" scene; in bar.rs drop the `BarMode::Find` early return and its label arm; in
//! state.rs drop `BarMode::Find`, the `find` field and its init, make `E::Found { .. } => {}`
//! and `K::Find => {}`, and match `BarMode::NewTab` alone in `open_bar`; in poke.rs drop the
//! `find`/`find-next` steps and the find line of `dump`.

use lointain_engine::Command;
use rune::{El, Key, KeyEvent, Transition, Tx, el, icon, row, text, text_input};

use crate::look::Edges;
use crate::icons;
use crate::look::Look;
use crate::state::{BarMode, State};

/// What Chromium last reported for the current search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub count: u32,
    pub active: u32,
}

/// The text Chromium is searching for, so poll knows when the field changed.
#[derive(Default)]
pub struct Find {
    pub searched: String,
    pub found: Option<Found>,
}

pub fn open(s: &mut State, tx: &mut Tx) {
    let keep = s.find.searched.clone();
    s.open_bar(BarMode::Find, tx);
    // Reopening keeps the last words, selected, like every browser.
    let mut q = rune::TextEdit::new(&keep);
    q.set_selection(0, keep.len());
    s.bar.query = q;
    s.find.searched.clear();
}

/// Starts a new search when the field changed.
pub fn poll(s: &mut State) -> bool {
    let finding = s.bar.open && s.bar.mode == BarMode::Find;
    if !finding && s.find.found.is_some() {
        // Closed some other way (a click outside, the window losing focus): clear the
        // highlights, keep the words for next time.
        if let Some(t) = s.b.current().active {
            s.engine.send(Command::StopFinding(t.0));
        }
        s.find.found = None;
        return true;
    }
    if !finding || s.bar.query.text == s.find.searched {
        return false;
    }
    s.find.searched = s.bar.query.text.clone();
    s.find.found = None;
    if let Some(t) = s.b.current().active {
        s.engine.send(Command::Find { tab: t.0, text: s.find.searched.clone(), forward: true, next: false });
    }
    true
}

pub fn on_found(s: &mut State, tab: u64, count: u32, active: u32, last: bool) {
    if s.b.current().active.map(|t| t.0) == Some(tab) {
        // PDFs report an intermediate (0, 0, last=false) before the real count on each keystroke;
        // ignore it so the find pill does not flash red "No matches".
        if count == 0 && !last {
            return;
        }
        s.find.found = Some(Found { count, active });
    }
}

/// Enter: next match, ⇧Enter: previous. Esc closes and clears the highlights.
pub fn field_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Enter => {
            if let Some(t) = s.b.current().active
                && !s.find.searched.is_empty()
            {
                s.engine.send(Command::Find { tab: t.0, text: s.find.searched.clone(), forward: !ev.mods.shift, next: true });
            }
            true
        }
        Key::Escape => {
            close(s, tx);
            true
        }
        _ if ev.is_command('f') => {
            close(s, tx);
            true
        }
        _ => false,
    }
}

pub fn close(s: &mut State, tx: &mut Tx) {
    if let Some(t) = s.b.current().active {
        s.engine.send(Command::StopFinding(t.0));
    }
    s.find.found = None;
    s.close_bar(tx);
}

/// The pill, placed at the page card's top right.
pub fn view(s: &State, l: &Look) -> El {
    let field = text_input(&s.bar.query, l.font(14.0, 450.0))
        .key(crate::bar::INPUT)
        .label("Find in page")
        .placeholder("Find in page", l.muted)
        .color(l.ink)
        .caret(l.accent, l.accent.alpha(0.3))
        .grow(1.0)
        .h(36.0)
        .align_y(rune::Align::Center)
        .autofocus()
        .on_edit(|s: &mut State| &mut s.bar.query)
        .on_input_key(field_key);
    let count = match (s.find.found, s.find.searched.is_empty()) {
        (_, true) => String::new(),
        (None, false) => "…".into(),
        (Some(Found { count: 0, .. }), false) => "No matches".into(),
        (Some(f), false) => format!("{} of {}", f.active.max(1), f.count),
    };
    let none = s.find.found.is_some_and(|f| f.count == 0) && !s.find.searched.is_empty();
    let mut pill = row()
        .key("find")
        .role("search")
        .label("Find in page")
        .w(340.0)
        .h(44.0)
        .px(14.0)
        .gap(10.0)
        .center_y()
        .radius(s.theme.radius.control + 6.0)
        // Solid: a small pill over a bright page reads better than a blur, in every theme.
        .fill(l.surface)
        .edge(if none { (l.border_bar.0.max(1.0), l.accent.alpha(0.7)) } else { l.border_bar })
        // The find bar is smaller than the command bar: the same shadow, scaled down.
        .shade(l.shadow_bar.map(|(y, b, c)| (y * 0.42, b * 0.5, c.alpha(c.a * 0.82))))
        .on_press(|_s: &mut State| {})
        // A modal, so its `autofocus` field takes the keys as soon as it opens.
        .modal_tx(true, |s: &mut State, tx| close(s, tx)) // sweep: allow, one of a pair with the backdrop's close below; a_click_outside_closes_find checks the pair
        .child(icon(&icons::SEARCH, 16.0).color(l.muted))
        .child(field)
        .child(text(count).font(l.font(12.0, 550.0)).color(if none { l.accent } else { l.muted }))
        .child(el().w(1.0).h(18.0).fill(l.line))
        .child(crate::bar::key_cap(l, "esc"));
    if s.theme.motion.bar > 0.0 {
        pill = pill.transition(Transition::offset(0.0, -8.0).combined(Transition::opacity()));
    }
    let [x, y, w, _] = s.slot.unwrap_or([0.0, 0.0, 800.0, 600.0]);
    el().w_full().h_full().on_press(|s: &mut State, tx: &mut rune::Tx| close(s, tx)).child(pill.absolute(x + w - 340.0 - 14.0, y + 12.0)) // sweep: allow, one of a pair with the modal's close above; a_click_outside_closes_find checks the pair
}
