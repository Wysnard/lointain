//! One thing the command bar found. A `ResultRow` is told once how it stands, and hands out parts
//! that each know when they show: what Return does on the selected row only, its number on the
//! others. The caller gives `view` all of them, in its own order.

use crate::Text;
use rune::{Color, Cursor, El, Span, col, el, icon, rich, row, text};

use crate::bar::{RESULT_ROW, SCOPED_ROW, key_cap, marker, return_cap, row_number, row_radius};
use crate::{Look, icons};

/// The most room a value takes at a row's end.
const VALUE_W: f32 = 200.0;
/// The width of [`row_number`].
const NUMBER_W: f32 = 22.0;

/// A button beside a field that has the keys: no Tab stops there, and a press leaves the caret in the
/// field.
pub(crate) fn beside_field(face: El) -> rune_headless::Button {
    rune_headless::Button::new(face).focusable(false).preserve_focus_on_press(true)
}

/// One thing the bar found, and what Return does with it.
pub struct ResultRow<'a> {
    l: &'a Look,
    title: String,
    hits: Option<&'a [usize]>,
    selected: bool,
    slides: bool,
    danger: bool,
    warned: bool,
    current: bool,
    leads_on: bool,
    two_lines: bool,
    number: Option<usize>,
    lit: bool,
    height: Option<f32>,
    ink: Option<Color>,
}

impl<'a> ResultRow<'a> {
    /// A row that says `title`, at rest.
    pub fn new(l: &'a Look, title: impl Into<String>) -> Self {
        ResultRow { l, title: title.into(), hits: None, selected: false, slides: false, danger: false, warned: false, current: false, leads_on: false, two_lines: false, number: None, lit: false, height: None, ink: None }
    }

    /// The letters that matched, by their place in the title. They stay dark and the rest fades.
    pub fn hits(mut self, at: &'a [usize]) -> Self {
        self.hits = Some(at);
        self
    }

    /// Return runs this one: it has the wash and the mark at its edge, and says what Return does.
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }

    /// The caller draws the wash and the mark, as one that slides from row to row.
    pub fn slides(mut self, on: bool) -> Self {
        self.slides = on;
        self
    }

    /// It destroys something: red once it is selected.
    pub fn danger(mut self, on: bool) -> Self {
        self.danger = on;
        self
    }

    /// Only its wash is red: a harmless row in a scope that destroys something.
    pub fn warned(mut self, on: bool) -> Self {
        self.warned = on;
        self
    }

    /// It is what is set now: it says so, and Return has nothing to do.
    pub fn current(mut self, on: bool) -> Self {
        self.current = on;
        self
    }

    /// Right has more to do with it.
    pub fn leads_on(mut self, on: bool) -> Self {
        self.leads_on = on;
        self
    }

    /// The detail goes under the title: the rows of a scope.
    pub fn two_lines(mut self, on: bool) -> Self {
        self.two_lines = on;
        self
    }

    /// The digit that runs it with ⌘.
    pub fn number(mut self, n: Option<usize>) -> Self {
        self.number = n;
        self
    }

    /// ⌘ is held: the digit is all that is left to press.
    pub fn lit(mut self, on: bool) -> Self {
        self.lit = on;
        self
    }

    /// Another height, for a list that is not the bar's own.
    pub fn height(mut self, h: f32) -> Self {
        self.height = Some(h);
        self
    }

    /// The title's colour on a card with colours of its own.
    pub(crate) fn ink(mut self, c: Color) -> Self {
        self.ink = Some(c);
        self
    }

    /// What it is, before the title: an icon, a site's mark or a Space's dot.
    pub fn lead(&self, mark: El) -> Option<El> {
        Some(lead_slot(mark, if self.two_lines { 22.0 } else { 20.0 }))
    }

    /// The title, and more about it, fainter: a site's address. It gives way first.
    pub fn words(&self, detail: &str) -> Option<El> {
        let l = self.l;
        let ink = if self.danger && self.selected { l.danger_tone().ink } else { self.ink.unwrap_or(l.foreground) };
        let font = l.font(Text::Title, if self.selected { 600.0 } else { 450.0 });
        let title = match self.hits {
            Some(at) => rich(self.title.clone(), spans(&self.title, at, l.foreground)).font(font).color(l.muted_foreground),
            None => text(self.title.clone()).font(font).color(ink),
        };
        let title = title.truncate();
        let detail = (!detail.is_empty()).then(|| text(detail.to_string()).font(l.font(Text::Detail, 400.0)).color(l.quiet).truncate());
        Some(if self.two_lines { col().grow(1.0).min_w(0.0).gap(1.0).child(title).children(detail) } else { one_line(title.min_w(0.0).shrink_by(1.0), detail) })
    }

    /// A word at its end until it is selected: "Switch to tab".
    pub fn note(&self, words: Option<&str>) -> Option<El> {
        let l = self.l;
        let font = if self.two_lines { l.font(Text::Note, 500.0) } else { l.font(Text::Note, 480.0) };
        words.filter(|_| !self.selected).map(|w| text(w.to_string()).font(font).color(l.muted_foreground).shrink_by(0.0))
    }

    /// What it is set to now, for a setting: "On". It stays when the row is selected, before what
    /// Return does, and a long one is cut short.
    pub fn value(&self, words: Option<&str>) -> Option<El> {
        let l = self.l;
        let ink = if self.selected { l.foreground } else { l.muted_foreground };
        words.map(|w| text(w.to_string()).key("row-value").font(l.font(Text::Detail, 500.0)).color(ink).truncate().max_w(VALUE_W).shrink_by(0.0))
    }

    /// Says that it is what is set now, when it is. The selected row of one line has a check where
    /// its `action` would be.
    pub fn now(&self) -> Option<El> {
        (self.current && (self.two_lines || !self.selected)).then(|| current_pill(self.l))
    }

    /// The command's own shortcut, when there is one.
    pub fn keys(&self, keys: &str) -> Option<El> {
        (!keys.is_empty()).then(|| key_cap(self.l, keys).key("row-keys").shrink_by(0.0))
    }

    /// Its number, until it is selected: the row then says ↵ there.
    pub fn digit(&self) -> Option<El> {
        self.number.filter(|_| !self.selected).map(|n| row_number(self.l, n, self.lit))
    }

    /// Its number, or as much room on a row past the ninth: for a list whose `value`s stand in one
    /// column.
    pub fn digit_or_room(&self) -> Option<El> {
        self.digit().or_else(|| (!self.selected).then(|| el().w(self.l.tall(NUMBER_W)).shrink_by(0.0)))
    }

    /// What Right does, on a selected row that leads on. A button named `label`: a press on it does
    /// the same.
    pub fn options(&self, label: &str) -> Option<El> {
        let l = self.l;
        (self.selected && self.leads_on).then(|| {
            let cue = row()
                .shrink_by(0.0)
                .gap(5.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .child(key_cap(l, "→"))
                .child(text("Options").font(l.font(Text::Note, 450.0)).color(l.muted_foreground));
            beside_field(cue).label(label).build()
        })
    }

    /// The line between what Right does and what Return does, on a row that says both.
    pub fn rule(&self) -> Option<El> {
        (self.selected && self.leads_on && !self.current).then(|| el().w(1.0).h(self.l.tall(12.0)).fill(self.l.border).shrink_by(0.0))
    }

    /// What Return does, on the selected row: the verb, and its key. `chord` is what is held with
    /// it ("⌘↵"), in place of its sign. An empty `verb` leaves the key alone, where there is no room.
    pub fn action(&self, verb: &str, chord: Option<&str>) -> Option<El> {
        let l = self.l;
        if !self.selected {
            return None;
        }
        if self.current {
            return (!self.two_lines).then(|| icon(&icons::CHECK, 14.0).color(l.primary));
        }
        let mut cue = row().key("row-action").shrink_by(0.0).gap(8.0).center_y();
        if !verb.is_empty() {
            let (weight, ink) = if self.danger { (600.0, l.danger_tone().ink) } else { (450.0, l.muted_foreground) };
            cue = cue.child(text(verb.to_string()).font(l.font(Text::Detail, weight)).color(ink));
        }
        Some(cue.child(return_cap(l, self.danger, chord)))
    }

    /// How it looks, for a caller that makes it something else than an option of a list: `parts` in
    /// it from the start to the end. One that is `None` is left out.
    pub fn face(&self, parts: impl IntoIterator<Item = Option<El>>) -> El {
        let l = self.l;
        let (h, px) = if self.two_lines { (l.tall(SCOPED_ROW), 12.0) } else { (l.tall(RESULT_ROW), 13.0) };
        let h = self.height.unwrap_or(h);
        let mut r = row().cursor(Cursor::Pointer).w_full().h(h).px(px).gap(12.0).center_y().radius(row_radius(l.t.radius.bar));
        if let Some(n) = self.number {
            r = r.shortcut_hint(format!("⌘{n}"));
        }
        r = r.children(parts.into_iter().flatten().collect::<Vec<_>>());
        if self.selected && !self.slides {
            let red = (self.danger || self.warned).then(|| l.danger_tone());
            r = r.fill(red.map_or_else(|| l.accent, |t| t.row_fill)).child(marker(red.map_or(l.primary, |t| t.ink), h));
        }
        r
    }

    /// The row, with `parts` in it: an option of the list. What a press does is the caller's.
    pub fn view(&self, parts: impl IntoIterator<Item = Option<El>>) -> El {
        self.face(parts).role("option").label(self.title.clone()).checked(self.selected)
    }
}

/// The letters at `hits` of `title`, in `ink`, a span for each run of them.
fn spans(title: &str, hits: &[usize], ink: Color) -> Vec<Span> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, (at, ch)) in title.char_indices().enumerate() {
        if hits.contains(&i) {
            match runs.last_mut() {
                Some(run) if run.1 == at => run.1 = at + ch.len_utf8(),
                _ => runs.push((at, at + ch.len_utf8())),
            }
        }
    }
    runs.into_iter().map(|(a, b)| Span::new(a, b).color(ink)).collect()
}

/// The square a row's mark sits in.
pub(crate) fn lead_slot(mark: El, size: f32) -> El {
    row().size(size, size).shrink_by(0.0).center().child(mark)
}

/// A title, and its detail beside it when there is one. The detail gives way first.
pub(crate) fn one_line(title: El, detail: Option<El>) -> El {
    match detail {
        Some(d) => row().grow(1.0).min_w(0.0).gap(10.0).center_y().child(title).child(d.min_w(0.0).shrink_by(4.0)),
        None => title.grow(1.0),
    }
}

fn current_pill(l: &Look) -> El {
    row()
        .h(l.tall(20.0))
        .px(7.0)
        .gap(4.0)
        .center_y()
        .radius(10.0)
        .fill(l.muted)
        .child(icon(&icons::CHECK, 11.0).color(l.muted_foreground))
        .child(text("Current").font(l.font(Text::Note, 600.0)).color(l.muted_foreground))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bar::{ScopeLead, agent_line};
    use lointain_core::theme::Theme;
    use rune::{Cx, Env, Runtime, TextEdit};

    /// Each part knows when it shows, whatever else is true of the row: a caller gives all of them.
    #[test]
    fn what_shows_follows_the_state() {
        let t = Theme::default_theme();
        let l = Look::new(&t, t.space_color(0));
        for bits in 0..64u32 {
            let [selected, danger, current, leads_on, two_lines, numbered] = [0, 1, 2, 3, 4, 5].map(|i| bits >> i & 1 == 1);
            let r = ResultRow::new(&l, "A").selected(selected).danger(danger).current(current).leads_on(leads_on).two_lines(two_lines).number(numbered.then_some(3));
            let shows = |e: Option<El>| e.is_some();
            // What Return does, or that there is nothing to do, is said on the selected row only.
            assert_eq!(shows(r.action("Open", None)), selected && !(current && two_lines), "{bits:06b}");
            // Its number is where the row says ↵ once it is selected, and a note gives way to the verb.
            assert_eq!(shows(r.digit()), numbered && !selected);
            assert_eq!(shows(r.digit_or_room()), !selected);
            assert_eq!(shows(r.note(Some("Switch to tab"))), !selected);
            // What a setting is set to is said on every row.
            assert!(shows(r.value(Some("On"))) && !shows(r.value(None)));
            // What is set now is said once: by the pill, or by the check in place of the action.
            assert_eq!(shows(r.now()), current && (two_lines || !selected));
            assert_eq!(usize::from(shows(r.now())) + usize::from(current && shows(r.action("", None))), usize::from(current));
            // Right's part, and the line after it only when Return has something to say too.
            assert_eq!(shows(r.options("Options")), selected && leads_on);
            assert_eq!(shows(r.rule()), shows(r.options("Options")) && !current);
            assert!(!shows(r.keys("")) && shows(r.keys("⌘K")) && !shows(r.note(None)));
        }
    }

    #[derive(Default)]
    struct Shown {
        typed: TextEdit,
        pressed: usize,
    }

    fn view(s: &Shown, _: &mut Cx<Shown>) -> El {
        let t = Theme::default_theme();
        let l = Look::new(&t, t.space_color(0));
        let press = |s: &mut Shown| s.pressed += 1;
        let field = rune::text_input(&s.typed, l.font(Text::Body, 400.0)).key("typed").w(200.0).h(30.0).on_edit(|s: &mut Shown| &mut s.typed);
        let options = ResultRow::new(&l, "Work").selected(true).leads_on(true).options("Space options").unwrap();
        let chip = crate::bar::BarParts::new(&l).chip(ScopeLead::Dot(l.space), "Work");
        let line = agent_line(&l, el(), "Ask your agent", None, "", false);
        col().size(400.0, 300.0).child(field).child(options.key("options").on_press(press)).child(chip.key("chip").on_press(press)).child(line.key("agent").on_press(press))
    }

    #[test]
    fn a_press_beside_the_field_leaves_the_caret_there() {
        let mut rt = Runtime::new(Shown::default(), view, (400.0, 300.0), Env::new(false, 1.0));
        rt.frame(0.1);
        rt.click("typed");
        rt.frame(0.1);
        for (i, key) in ["options", "chip", "agent"].into_iter().enumerate() {
            let [x, y, w, h] = rt.presented(key).unwrap().0;
            let (x, y) = (x + w / 2.0, y + h / 2.0);
            let caret = |rt: &Runtime<Shown>, when: &str| {
                let on = rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key);
                assert_eq!(on.as_deref(), Some("typed"), "{key}, {when}");
            };
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.frame(0.1);
            caret(&rt, "held");
            rt.pointer_up(x, y);
            rt.frame(0.1);
            caret(&rt, "let go");
            assert_eq!(rt.state.pressed, i + 1, "{key}");
            assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some(key) && e.focusable), "{key}: no Tab stops there");
        }
    }
}
