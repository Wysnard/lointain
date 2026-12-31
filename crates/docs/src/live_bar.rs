//! The command bar to type in, on its own page: `lointain_ui::bar` drawn over made-up tabs and
//! history. What matches, the scopes and their words are the browser's own rules
//! (`lointain_core`), so it answers as the browser does. Return only says what it would have done.
//! Not here: the scopes that need the real browser (the shelf, extensions, colours), and ⌘1 to ⌘9,
//! which belong to the browser this page is in. Tab walks the rows, so Escape on an empty bar gives
//! the keys back to the page: nobody is held here.

use lointain_core::commands::{self, Action, HistoryEntry, Item, Kind, Sources, Target};
use lointain_core::config::Config;
use lointain_core::keys::Keymap;
use lointain_core::scope::{self, BarScope, CommandScope, FollowupItem, FollowupTarget, PickSearchOutcome, VisualMode};
use lointain_core::{Browser, url};
use lointain_ui::bar::{self, BarParts, CommandBar, ScopeLead, Spacing};
use lointain_ui::button::{Button, IconButton};
use lointain_ui::result_row::ResultRow;
use lointain_ui::notice::Notice;
use lointain_ui::{Look, icons};
use rune::{El, Icon, Key, KeyEvent, Mods, PhysicalInput, PointerEvent, TextEdit, Tx, col, el, icon, text};

use crate::Docs;
use crate::parts::Width;

/// The most rows it lists.
const ROWS: usize = 8;
/// The most room for them. What does not fit is left out rather than scrolled to: in a web page the
/// wheel and a finger scroll the page, and a phone has no arrow keys.
const ROOM: f32 = 343.0;
/// The room for the whole bar and what it says, so the page under it stays where it is as rows
/// come and go.
const HEIGHT: f32 = 536.0;

// ---- What it searches ---------------------------------------------------------------------------

/// Made-up tabs, Spaces and history.
struct World {
    browser: Browser,
    history: Vec<HistoryEntry>,
    config: Config,
    keys: Keymap,
}

impl World {
    fn new() -> World {
        let mut browser = Browser::first_run(&["Personal".into(), "Italy trip".into()]);
        let (personal, trip) = (browser.spaces[0].id, browser.spaces[1].id);
        let tabs = [
            (trip, "https://www.dolomiti.org/en/hiking", "Hiking in the Dolomites"),
            (trip, "https://www.trenitalia.com/en.html", "Trenitalia"),
            (personal, "https://doc.rust-lang.org/book/", "The Rust Programming Language"),
            (personal, "https://rust-lang.github.io/async-book/", "Rust async book"),
            (personal, "https://news.ycombinator.com/", "Hacker News"),
            (personal, "https://en.wikipedia.org/wiki/Tide", "Tide"),
        ];
        for (space, address, title) in tabs {
            let id = browser.new_tab(space, address).expect("a made-up tab opens");
            browser.tab_mut(id).expect("it is there").title = title.into();
        }
        let _ = browser.switch_space(personal);
        let visited = |url: &str, title: &str, visits, last| HistoryEntry { url: url.into(), title: title.into(), visits, last };
        let history = vec![
            visited("https://github.com/rust-lang/rust", "rust-lang/rust", 14, 9),
            visited("https://www.gnu.org/software/emacs/", "GNU Emacs", 6, 8),
            visited("https://zoom.earth/", "Zoom Earth", 3, 7),
            visited("https://docs.rs/", "Docs.rs", 9, 6),
        ];
        World { browser, history, config: Config::default(), keys: Keymap::default() }
    }

    /// Ranks `query` as the browser does, a heading's rows side by side. `offered`: the address
    /// the field completes it to.
    fn found(&self, query: &str, offered: Option<&commands::Completion>) -> Vec<Item> {
        if query.trim().is_empty() {
            let sp = self.browser.current();
            let mut items = commands::here_actions(&self.browser, true);
            let tabs = sp.ordered().filter(|t| Some(*t) != sp.active).filter_map(|t| self.browser.tab(t));
            items.extend(tabs.map(|t| Item { kind: Kind::Tab, title: t.label(), subtitle: url::display(&t.url), target: Target::Tab(t.id), score: 0, hits: vec![] }));
            return items;
        }
        let search = &self.config.search;
        let mut items = commands::rank(query, &Sources {
            browser: &self.browser,
            history: &self.history,
            now: 9,
            picks: &[],
            mods: &[],
            search_template: &search.url,
            search_name: &search.name,
            preview_pdfs: false,
        });
        // No notice is up here, so nothing answers one.
        items.retain(|it| !matches!(it.target, Target::Action(Action::DismissToast | Action::ToastAction)));
        commands::settle_private(&mut items, &self.browser, query);
        if let Some(c) = offered {
            commands::lead_with_completion(&mut items, &self.browser, c);
        }
        items.truncate(ROWS);
        commands::group_by_kind(items, true)
    }

    /// The rows of a scope, or `None` for one that needs the real browser.
    fn rows_of(&self, sc: &BarScope, typed: &str, carried: &str) -> Option<Vec<FollowupItem>> {
        let (b, search) = (&self.browser, &self.config.search);
        Some(match sc {
            BarScope::SearchPicker => scope::search_picker_followups(typed, carried, &search.name, &search.url, false, true),
            BarScope::SearchQuery { target } => scope::search_query_followups(*target, typed, &search.name, &search.url),
            BarScope::Space(id) => scope::space_scope_followups(b, *id, typed),
            BarScope::Folder(id) => scope::folder_scope_followups(b, *id, typed),
            BarScope::Command(c) => match c {
                CommandScope::NewSpace => scope::new_space_followups(b, typed),
                CommandScope::RenameSpace { space, .. } => scope::rename_space_followups(b, *space, typed),
                CommandScope::NewKeptFolder => scope::new_folder_followups(b, true, typed),
                CommandScope::NewRegularFolder => scope::new_folder_followups(b, false, typed),
                CommandScope::SplitWith => scope::split_with_followups(b, typed),
                CommandScope::NewTabInSplit => scope::new_tab_in_split_followups(typed, &search.name, &search.url),
                CommandScope::MoveTab => scope::move_tab_followups(b, typed),
                CommandScope::Zoom => scope::zoom_followups(typed),
                CommandScope::Spaces => scope::space_followups(b, typed),
                CommandScope::Settings => scope::settings_followups(&self.config, typed),
                CommandScope::SettingEdit(key) => scope::setting_edit_followups(&self.config, key, typed),
                CommandScope::ResetSettings => scope::reset_settings_followups(typed),
                _ => return None,
            },
        })
    }
}

fn world<R>(f: impl FnOnce(&World) -> R) -> R {
    thread_local! { static WORLD: World = World::new(); }
    WORLD.with(f)
}

// ---- What the keys do ---------------------------------------------------------------------------

/// What there is to pick from.
enum Rows {
    Found(Vec<Item>),
    Scoped(Vec<FollowupItem>),
}

impl Rows {
    fn len(&self) -> usize {
        match self {
            Rows::Found(r) => r.len(),
            Rows::Scoped(r) => r.len(),
        }
    }

    /// How many of the first ones are the buttons for the tab on screen, in one line.
    fn buttons(&self) -> usize {
        match self {
            Rows::Found(r) => r.iter().take_while(|it| it.kind == Kind::Here).count(),
            Rows::Scoped(_) => 0,
        }
    }
}

/// Where Return opens a page, by the keys held with it.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Opens {
    #[default]
    Here,
    NewTab,
    Private,
}

impl Opens {
    fn of(m: &Mods) -> Opens {
        match (m.cmd, m.shift) {
            (true, false) => Opens::NewTab,
            (true, true) => Opens::Private,
            _ => Opens::Here,
        }
    }

    /// The keys, and what Return does with them on a page. Nothing else changes with them held.
    fn cue(self, it: &Item) -> Option<(&'static str, &'static str)> {
        let page = matches!(it.kind, Kind::Tab | Kind::Open | Kind::History | Kind::Search);
        match self {
            Opens::NewTab if page && it.kind != Kind::Tab => Some(("⌘↵", "New tab")),
            Opens::Private if page => Some(("⇧⌘↵", "Private")),
            _ => None,
        }
    }
}

/// What was typed in the bar, where it is, and what Return last did.
#[derive(Default)]
pub struct LiveBar {
    typed: TextEdit,
    scope: Option<BarScope>,
    /// What was typed before the scope: it comes back with Escape.
    carried: String,
    /// `None` until the arrows or the pointer move it.
    sel: Option<usize>,
    /// ⌥ is held, or the page's own control says so: Return is the agent's.
    agent: bool,
    /// The agent's line was pressed with no words yet: the task is typed next, and plain Return
    /// hands it over.
    asking: bool,
    /// ⌘ or ⇧⌘ is held: Return opens a page somewhere else.
    opens: Opens,
    /// The person deleted: the rest of an address is not offered again until they type on.
    deleted: bool,
    len: usize,
    said: Option<String>,
}

/// What the page's buttons show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    Empty,
    Results,
    Scope,
    Destructive,
    Agent,
}

pub const SHOWS: [(Show, &str); 5] =
    [(Show::Empty, "Empty"), (Show::Results, "Results"), (Show::Scope, "In a Space"), (Show::Destructive, "Destructive"), (Show::Agent, "For your agent")];

impl LiveBar {
    /// What fits of what was found.
    fn rows(&self) -> Rows {
        self.found().0
    }

    /// The rows that fit, and how many there are.
    fn found(&self) -> (Rows, usize) {
        let mut rows = world(|w| match &self.scope {
            None => Rows::Found(w.found(&self.typed.text, self.offered().as_ref())),
            Some(sc) => Rows::Scoped(w.rows_of(sc, &self.typed.text, &self.carried).unwrap_or_default()),
        });
        let all = rows.len();
        let n = fits(&rows, self.typed.text.trim().is_empty());
        match &mut rows {
            Rows::Found(r) => r.truncate(n),
            Rows::Scoped(r) => r.truncate(n),
        }
        (rows, all)
    }

    /// The row Return runs. The buttons for the tab on screen are only reached by the arrows.
    fn selected(&self, rows: &Rows) -> Option<usize> {
        let first = rows.buttons();
        let first = if first == rows.len() { 0 } else { first };
        (rows.len() > 0 && !self.agent).then(|| self.sel.unwrap_or(first).min(rows.len() - 1))
    }

    /// The rest of an address, faint after what is typed.
    fn completion(&self) -> Option<commands::Completion> {
        if self.agent || self.sel.is_some_and(|s| s > 0) { None } else { self.offered() }
    }

    /// The visited address that starts with what is typed.
    fn offered(&self) -> Option<commands::Completion> {
        if self.scope.is_some() || self.deleted {
            return None;
        }
        world(|w| commands::inline_completion(&self.typed.text, &w.history, 9))
    }

    fn write(&mut self, words: &str) {
        let focused = self.typed.focused;
        self.typed = TextEdit::new(words);
        self.typed.focused = focused;
        self.len = words.len();
        (self.sel, self.deleted, self.agent, self.asking) = (None, false, false, false);
    }

    /// Nothing for Escape to clear.
    fn is_empty(&self) -> bool {
        self.scope.is_none() && self.typed.text.is_empty() && self.said.is_none() && !self.agent
    }

    /// The next letter replaces the words.
    fn select_words(&mut self) {
        (self.typed.anchor, self.typed.focus) = (0, self.typed.text.len());
    }

    /// The text changed under the person's keys.
    fn changed(&mut self) {
        self.deleted = self.typed.text.len() < self.len;
        self.len = self.typed.text.len();
        (self.sel, self.agent, self.said) = (None, self.asking, None);
    }

    fn enter(&mut self, sc: BarScope, carried: String) -> bool {
        let Some(rows) = world(|w| w.rows_of(&sc, "", &carried)) else { return false };
        self.write("");
        let first = scope::initial_scope_sel(&sc, &rows);
        (self.scope, self.carried, self.sel, self.said) = (Some(sc), carried, (first > 0).then_some(first), None);
        true
    }

    /// One scope back, with what was typed there.
    fn leave(&mut self) -> bool {
        let Some((next, words, carried)) = scope::pop_scope(self.scope.as_ref(), &self.typed.text, &self.carried) else { return false };
        self.write(&words);
        (self.scope, self.carried, self.said) = (next, carried, None);
        true
    }

    /// What Right would open for the selected row.
    fn more(&self, rows: &Rows) -> Option<(BarScope, String)> {
        let (Rows::Found(items), Some(sel)) = (rows, self.selected(rows)) else { return None };
        let to = scope::enter_scope(None, items.get(sel), &self.typed.text, sel, self.completion().is_some())?;
        world(|w| w.rows_of(&to.0, "", "").is_some()).then_some(to)
    }

    /// One row down or up. Tab does the same, and walks the line of buttons one by one.
    fn step(&mut self, down: bool, tab: bool) {
        let rows = self.rows();
        let (n, line) = (rows.len(), rows.buttons());
        (self.agent, self.asking) = (false, false);
        let Some(at) = self.selected(&rows) else { return };
        // The buttons are one line: the arrows step over it.
        self.sel = Some(match (down, at < line && !tab) {
            (true, true) => line % n,
            (false, true) => n - 1,
            (true, false) => (at + 1) % n,
            (false, false) if at == line && line > 0 && !tab => 0,
            (false, false) => (at + n - 1) % n,
        });
    }

    /// Runs the selected row, or hands the words over with ⌥: here, it says so.
    fn run(&mut self, at: Option<usize>) {
        let rows = self.rows();
        let Some(at) = at.or(self.selected(&rows)) else {
            let words = self.typed.text.trim();
            self.said = (self.agent && !words.is_empty()).then(|| format!("Would ask your agent: “{words}”"));
            return;
        };
        match &rows {
            Rows::Found(items) => {
                let Some(it) = items.get(at) else { return };
                self.said = Some(would(it, self.opens));
            }
            Rows::Scoped(items) => {
                let Some(it) = items.get(at) else { return };
                match &it.target {
                    FollowupTarget::Cancel => {
                        self.leave();
                        return;
                    }
                    FollowupTarget::EnterScope(c) if self.enter(BarScope::Command(*c), String::new()) => return,
                    FollowupTarget::PickSearch(target) => {
                        let picked = world(|w| scope::pick_search_step(*target, &self.carried, &w.config.search.name, &w.config.search.url));
                        if let PickSearchOutcome::EnterQuery(sc) = picked {
                            self.enter(sc, String::new());
                            return;
                        }
                    }
                    _ => {}
                }
                self.said = Some(format!("Would run “{}”", it.title.trim_end_matches('…')));
            }
        }
    }

    /// A key in the field. False leaves it to the field, or to the page.
    fn key(&mut self, ev: &KeyEvent) -> bool {
        let m = &ev.mods;
        let plain = !m.cmd && !m.alt && !m.ctrl && !m.shift;
        let rows = self.rows();
        match &ev.key {
            Key::Down | Key::Up if plain => self.step(ev.key == Key::Down, false),
            Key::Tab if !m.cmd && !m.alt && !m.ctrl => self.step(!m.shift, true),
            Key::Enter if m.alt && self.scope.is_none() => {
                self.agent = true;
                self.run(None);
            }
            Key::Enter => {
                (self.opens, self.agent) = (Opens::of(m), self.asking);
                self.run(None);
                // The browser's bar closes here. The next word starts afresh.
                if self.said.is_some() {
                    self.select_words();
                }
            }
            Key::Left | Key::Right if plain && self.typed.text.is_empty() && self.selected(&rows).is_some_and(|s| s < rows.buttons()) => {
                let at = self.selected(&rows).unwrap_or(0);
                self.sel = Some(if ev.key == Key::Right { (at + 1).min(rows.buttons() - 1) } else { at.saturating_sub(1) });
            }
            Key::Right if plain => {
                let t = &self.typed;
                if t.anchor != t.focus || t.focus != t.text.len() || t.preedit().is_some() {
                    return false;
                }
                if let Some(c) = self.completion() {
                    self.write(&c.host);
                } else if let Some((sc, carried)) = self.more(&rows) {
                    return self.enter(sc, carried);
                } else {
                    return false;
                }
            }
            Key::Backspace if plain && self.scope.is_some() && self.typed.text.is_empty() => return self.leave(),
            Key::Escape => {
                if self.scope.is_some() {
                    return self.leave();
                }
                self.write("");
                self.said = None;
            }
            _ => return false,
        }
        true
    }

    pub fn show(&mut self, what: Show) {
        *self = LiveBar::default();
        match what {
            Show::Empty => {}
            Show::Results => {
                self.write("rust");
                self.select_words();
            }
            Show::Scope => {
                let trip = world(|w| w.browser.spaces[1].id);
                self.enter(BarScope::Space(trip), String::new());
            }
            Show::Destructive => {
                self.enter(BarScope::Command(CommandScope::ResetSettings), String::new());
            }
            Show::Agent => {
                self.write("find a hut near Tre Cime");
                self.select_words();
                (self.agent, self.asking) = (true, true);
            }
        }
    }

    #[cfg(test)]
    pub fn words(&self) -> &str {
        &self.typed.text
    }

    /// Which of the page's buttons it is at, if any: the keys lead further.
    pub fn shown(&self) -> Option<Show> {
        match &self.scope {
            _ if self.agent => Some(Show::Agent),
            Some(BarScope::Command(CommandScope::ResetSettings)) => Some(Show::Destructive),
            Some(BarScope::Space(_)) => Some(Show::Scope),
            Some(_) => None,
            None if self.typed.text.trim().is_empty() => Some(Show::Empty),
            None => Some(Show::Results),
        }
    }
}

/// What Return would have done, in the browser.
fn would(it: &Item, opens: Opens) -> String {
    let t = &it.title;
    match (it.kind, opens.cue(it).map(|_| opens)) {
        (Kind::Search, None) => format!("Would search for “{t}”"),
        (Kind::Search, Some(Opens::Private)) => format!("Would search for “{t}” privately"),
        (Kind::Search, Some(_)) => format!("Would search for “{t}” in a new tab"),
        (_, Some(Opens::Private)) => format!("Would open “{t}” privately"),
        (_, Some(_)) => format!("Would open “{t}” in a new tab"),
        (Kind::Tab, None) => format!("Would switch to “{t}”"),
        (Kind::Space, None) if here(it) => format!("Would show what to do with “{t}”"),
        (Kind::Space, None) => format!("Would switch to the Space “{t}”"),
        (Kind::Open | Kind::History, None) => format!("Would open “{t}”"),
        (Kind::Command | Kind::Here, None) => format!("Would run “{t}”"),
    }
}

/// The Space on screen is `it`.
fn here(it: &Item) -> bool {
    matches!(it.target, Target::Space(id) if world(|w| id == w.browser.active_space))
}

/// What Return does with a row. Every made-up tab is open.
fn verb(it: &Item) -> &'static str {
    it.verb(true, here(it))
}

fn destroys(it: &Item) -> bool {
    matches!(it.target, Target::Action(Action::DeleteSpace | Action::EndPrivate | Action::SignOutSpace | Action::ForgetUnusedLogins))
}

// ---- How it is drawn ----------------------------------------------------------------------------

fn bar_of(s: &mut Docs) -> &mut LiveBar {
    &mut s.play.bar
}

fn field_key(s: &mut Docs, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let b = bar_of(s);
    if ev.key == Key::Escape && b.is_empty() {
        tx.blur();
        return true;
    }
    let took = b.key(ev);
    if took {
        if let Some(i) = b.selected(&b.rows()) {
            tx.scroll_into_view(format!("live-row-{i}"));
        }
        tx.instant();
    }
    took
}

fn press_row(i: usize) -> impl Fn(&mut Docs, &mut Tx) + 'static {
    move |s, tx| {
        bar_of(s).sel = Some(i);
        bar_of(s).run(Some(i));
        // Typing goes on, as if Return had been pressed.
        tx.focus("live-bar", false);
    }
}

/// The row under the pointer is the selected one, as in the browser.
fn point_at(i: usize) -> impl Fn(&mut Docs, PointerEvent, &mut Tx) + 'static {
    move |s, _, tx| {
        let b = bar_of(s);
        if b.agent || b.selected(&b.rows()) == Some(i) {
            tx.live_only();
        } else {
            b.sel = Some(i);
            tx.instant();
        }
    }
}

fn dot(c: rune::Color, size: f32, l: &Look) -> El {
    el().size(size, size).radius(size / 2.0).fill(c).border(1.0, l.border)
}

fn space_dot(l: &Look, id: lointain_core::SpaceId, size: f32) -> El {
    dot(world(|w| w.browser.space(id).map_or(l.muted_foreground, |sp| l.space_of(sp))), size, l)
}

fn glyph_of(it: &Item) -> &'static Icon {
    match it.target {
        _ if destroys(it) => &icons::TRASH,
        Target::Action(Action::KeepTab) => &icons::BOOKMARK,
        Target::Action(Action::PinTab) => &icons::PIN,
        Target::Action(Action::NewTabInSplit) => &icons::SPLIT,
        Target::Action(Action::CopyUrl) => &icons::LINK,
        _ => icons::for_kind(it.kind),
    }
}

/// How many of `rows` fit in the room there is, with the headings over them.
fn fits(rows: &Rows, empty: bool) -> usize {
    let room = Spacing::of(crate::theme_for(lointain_core::derive::Mode::Light), matches!(rows, Rows::Scoped(_)));
    let (mut y, mut last) = (2.0 * room.pad - room.gap, None);
    for i in 0..rows.len() {
        let (group, h) = match rows {
            Rows::Found(r) if r[i].kind == Kind::Here && i > 0 => continue,
            Rows::Found(r) if r[i].kind == Kind::Here => (Some(r[i].kind.section()), bar::HERE_H),
            Rows::Found(r) => ((empty || i > 0).then(|| r[i].kind.section()), room.row),
            Rows::Scoped(r) => (r[i].group.filter(|_| empty), room.row),
        };
        if group.is_some() && group != last {
            y += if i > 0 { room.divider() + room.gap } else { 0.0 } + room.heading + room.gap;
            last = group;
        }
        y += h + room.gap;
        if y > ROOM {
            return i;
        }
    }
    rows.len()
}

/// The bar, and under it what Return did.
pub fn view(b: &LiveBar, l: &Look, w: Width) -> El {
    let (rows, all) = b.found();
    let sel = b.selected(&rows);
    let scoped = b.scope.is_some();
    let phone = w == Width::Phone;
    let mode = match &rows {
        Rows::Found(items) => scope::visual_mode(None, sel.and_then(|s| items.get(s)), &b.typed.text, sel.unwrap_or(0)),
        Rows::Scoped(_) => scope::visual_mode(b.scope.as_ref(), None, &b.typed.text, 0),
    };
    let red = mode == VisualMode::Danger;
    let parts = BarParts::new(l).scoped(scoped).danger(red).one_line(b.completion().is_some() || lointain_core::url::is_address(&b.typed.text));

    // The line you type in.
    let placeholder = match &b.scope {
        // Beside the chip there is room for a word.
        Some(_) if phone => "Filter",
        Some(sc) => scope::placeholder(sc, !b.carried.trim().is_empty()),
        None if b.agent => "Type a task for your agent",
        None if phone => "Search or open a tab",
        None => "Search, open a tab, or run a command",
    };
    let completion = b.completion();
    let task = lointain_core::agent_task::reads_as_task(&b.typed.text);
    let mut field = parts.field(&b.typed, &scope::field_label(b.scope.as_ref(), false), placeholder)
        .key("live-bar")
        .on_edit(|s: &mut Docs| {
            // Pasted lines are one, as in the browser.
            s.play.bar.typed.set_single_line(true);
            &mut s.play.bar.typed
        })
        .on_input_change(|s: &mut Docs, tx: &mut Tx| {
            bar_of(s).changed();
            tx.instant();
        })
        .on_input_key(field_key)
        .on_physical_input(|s: &mut Docs, ev: &PhysicalInput, tx: &mut Tx| {
            let PhysicalInput::Modifiers(m) = ev else { return false };
            let b = bar_of(s);
            let held = (b.asking || m.alt && b.scope.is_none(), if b.scope.is_none() { Opens::of(m) } else { Opens::Here });
            if (b.agent, b.opens) == held {
                return false;
            }
            (b.agent, b.opens) = held;
            tx.instant();
            true
        });
    if let Some(i) = sel {
        field = field.active_descendant(format!("live-row-{i}"));
    }
    let slot = bar::field_slot(l, field, completion.as_ref().map(|c| parts.completion(&b.typed.text, &c.suffix)));
    let mut head = bar::head();
    head = match &b.scope {
        Some(sc) => {
            let name = match sc {
                BarScope::Space(id) => world(|w| w.browser.space(*id).map_or_else(String::new, |sp| sp.name.clone())),
                _ => scope::chip_label(sc, &b.carried, false),
            };
            let lead = match sc {
                BarScope::Space(id) => ScopeLead::Dot(world(|w| w.browser.space(*id).map_or(l.muted_foreground, |sp| l.space_of(sp)))),
                BarScope::SearchPicker => ScopeLead::Picker { words: !b.carried.trim().is_empty() },
                BarScope::SearchQuery { .. } => ScopeLead::Search(None),
                _ if red => ScopeLead::Command(&icons::TRASH),
                _ => ScopeLead::Command(&icons::COMMAND),
            };
            let leaves = matches!(lead, ScopeLead::Dot(_));
            let back = |s: &mut Docs, _: &mut Tx| {
                bar_of(s).leave();
            };
            let chip = parts.chip(lead, &name).key("live-scope");
            let chip = if leaves { chip.on_press(back) } else { chip };
            head.child(bar::beside(l, "scope", chip)).child(slot).child(bar::beside(l, "back", IconButton::new(l, &icons::BACKSPACE, "Back").secondary().press(back).key("live-back")))
        }
        None => {
            let glyph = match mode {
                _ if b.agent => &icons::SPARK,
                VisualMode::Danger => &icons::TRASH,
                VisualMode::Command => &icons::COMMAND,
                _ => &icons::SEARCH,
            };
            let head = head.child(bar::beside(l, "lead", parts.lead(glyph))).child(slot);
            let n = rows.len();
            if b.typed.text.trim().is_empty() || n == 0 || b.agent || task { head } else { head.child(bar::beside(l, "count", bar::count(l, if n < all { format!("{n} of {all} results") } else { format!("{n} result{}", if n == 1 { "" } else { "s" }) }))) }
        }
    };

    // What was found.
    let mut list = parts.list();
    let mut does = "Open";
    let mut keys_held = None;
    let more = b.more(&rows).is_some() && !b.typed.text.trim().is_empty();
    match &rows {
        Rows::Found(items) => {
            let typed = !b.typed.text.trim().is_empty();
            let mut last = None;
            for (i, it) in items.iter().enumerate() {
                let on = sel == Some(i);
                let top = typed && i == 0;
                if !top && last != Some(it.kind) {
                    let words = match it.kind {
                        Kind::Tab if typed => "Tabs and kept links",
                        Kind::Tab => "Recent",
                        kind => kind.section(),
                    };
                    if i > 0 {
                        list = list.child(parts.divider().key(format!("live-rule-{words}")));
                    }
                    list = list.child(parts.heading(words).key(format!("live-group-{words}")));
                    last = Some(it.kind);
                }
                let keys = match &it.target {
                    Target::Action(a) => world(|w| w.keys.hint(a.id())),
                    _ => String::new(),
                };
                let cue = if on { b.opens.cue(it) } else { None };
                let act = cue.map_or_else(|| verb(it), |c| c.1);
                if on {
                    does = if act == "Run command" { "Run" } else { act };
                    keys_held = cue.map(|c| c.0);
                }
                if it.kind == Kind::Here {
                    if i == 0 {
                        let buttons = items.iter().enumerate().take(rows.buttons()).map(|(i, it)| {
                            let keys = match &it.target {
                                Target::Action(a) if !phone => world(|w| w.keys.hint(a.id())),
                                _ => String::new(),
                            };
                            let b = Button::new(l, it.title.clone()).icon(glyph_of(it)).keys(keys).selected(sel == Some(i));
                            b.press(press_row(i)).key(format!("live-row-{i}"))
                        });
                        list = list.child(bar::here(buttons).key("live-here"));
                    }
                    continue;
                }
                let ink = if destroys(it) { l.danger_tone().ink } else { l.muted_foreground };
                let mark = match it.target {
                    Target::Space(id) => space_dot(l, id, 11.0),
                    _ => icon(glyph_of(it), 16.0).color(ink),
                };
                // A phone has room for the title.
                let detail = if phone && it.kind != Kind::Search { "" } else { it.detail(on, here(it)) };
                let row = ResultRow::new(l, it.title.clone()).selected(on).danger(destroys(it)).leads_on(on && more);
                let options = row.options(if it.kind == Kind::Space { "Space options" } else { "Command options" }).map(|cue| {
                    cue.key("live-options").on_press(|s: &mut Docs, _: &mut Tx| {
                        let b = bar_of(s);
                        if let Some((sc, carried)) = b.more(&b.rows()) {
                            b.enter(sc, carried);
                        }
                    })
                });
                let row = row.view([row.lead(mark), row.words(detail), row.keys(if phone { "" } else { &keys }), options, row.rule(), row.action(if phone { "" } else { act }, cue.map(|c| c.0))]);
                list = list.child(row.key(format!("live-row-{i}")).on_pointer_move_local(point_at(i)).on_press(press_row(i)));
            }
        }
        Rows::Scoped(items) => {
            let mut group = None;
            for (i, it) in items.iter().enumerate() {
                let on = sel == Some(i);
                if b.typed.text.trim().is_empty() && it.group != group && let Some(g) = it.group {
                    if group.is_some() {
                        list = list.child(parts.divider().key(format!("live-rule-{i}")));
                    }
                    list = list.child(parts.heading(g).key(format!("live-group-{i}")));
                    group = Some(g);
                }
                if on {
                    does = it.action_label;
                }
                let ink = if it.danger { l.danger_tone().ink } else { l.muted_foreground };
                let mark = match &it.target {
                    FollowupTarget::Space(id) if !matches!(b.scope, Some(BarScope::Space(_))) => space_dot(l, *id, 12.0),
                    FollowupTarget::Space(_) => icon(&icons::CHEVRON_RIGHT, 16.0).color(ink),
                    FollowupTarget::Cancel => icon(&icons::BACK, 16.0).color(l.muted_foreground),
                    FollowupTarget::ArchiveSpace(_) => icon(&icons::ARCHIVE, 16.0).color(ink),
                    FollowupTarget::RenameSpace { .. } | FollowupTarget::EnterScope(CommandScope::RenameSpace { .. }) => icon(&icons::PENCIL, 16.0).color(ink),
                    FollowupTarget::KeepCurrentInSpace(_) => icon(&icons::BOOKMARK, 16.0).color(ink),
                    FollowupTarget::MoveActiveTabToSpace(_) => icon(&icons::ARROW_UP_RIGHT, 16.0).color(ink),
                    FollowupTarget::SelectTab(_) | FollowupTarget::SplitWithTab(_) => icon(&icons::GLOBE, 16.0).color(ink),
                    FollowupTarget::SetConfig { .. } | FollowupTarget::EnterScope(CommandScope::Settings | CommandScope::SettingEdit(_)) => icon(&icons::SETTINGS, 17.0).color(ink),
                    _ if it.danger => icon(&icons::TRASH, 17.0).color(ink),
                    _ => icon(icons::for_kind(it.kind), 17.0).color(ink),
                };
                let current = it.action_label == "Current";
                let row = ResultRow::new(l, it.title.clone()).two_lines(true).selected(on).danger(it.danger).current(current);
                let row = row.view([row.lead(mark), row.words(&it.subtitle), row.note(it.badge.filter(|_| !current)), row.now(), row.action(if phone { "" } else { it.action_label }, None)]);
                list = list.child(row.key(format!("live-row-{i}")).on_pointer_move_local(point_at(i)).on_press(press_row(i)));
            }
            if items.is_empty() {
                let words = b.scope.as_ref().and_then(|sc| scope::empty_prompt(sc, &world(|w| w.config.search.name.clone())));
                list = list.child(bar::empty(l, words.unwrap_or_else(|| "No matching options. Clear the filter to see all.".into())).key("live-none"));
            }
        }
    }
    if b.agent {
        list = list.opacity(0.45);
    }

    // What the keys do.
    let mut foot = bar::foot(l).key("live-foot");
    if phone {
        foot = foot.gap(12.0);
    }
    if b.agent {
        foot = foot.child(bar::hint(l, if b.asking { "↵" } else { "⌥↵" }, "Ask your agent"));
    } else {
        if !phone && rows.len() > 1 && keys_held.is_none() {
            foot = foot.child(bar::hint(l, "↑↓", "Move"));
        }
        if sel.is_some() && !does.is_empty() {
            foot = foot.child(bar::hint(l, keys_held.unwrap_or("↵"), does));
        }
        let page = |o: Opens| match &rows {
            Rows::Found(items) if !phone && keys_held.is_none() => sel.and_then(|s| o.cue(&items[s])),
            _ => None,
        };
        for (keys, what) in [Opens::NewTab, Opens::Private].into_iter().filter_map(page) {
            foot = foot.child(bar::hint(l, keys, what));
        }
        if !phone && completion.is_some() {
            foot = foot.child(bar::hint(l, "→", "Complete"));
        } else if !phone && more {
            foot = foot.child(bar::hint(l, "→", "Options"));
        }
    }
    let foot = foot.child(el().grow(1.0));
    let nothing = b.is_empty();
    let foot = if phone || nothing { foot } else { foot.child(bar::hint(l, "esc", if scoped { "Back" } else { "Clear" })) };

    let mut card = CommandBar::new(l).head(head).list(list).foot(foot);
    if !scoped {
        let words = b.typed.text.trim();
        let line = bar::agent_line(l, icon(&icons::SPARK, 16.0).color(l.muted_foreground), "Ask your agent", (b.agent || task).then_some(words), if phone { "" } else if b.asking { "↵" } else { "⌥↵" }, b.agent);
        card = card.agent(bar::agent_strip(l, vec![line.key("live-agent").on_press(|s: &mut Docs, tx: &mut Tx| {
            let b = bar_of(s);
            (b.agent, b.asking) = (true, b.typed.text.trim().is_empty());
            b.run(None);
            tx.focus("live-bar", false);
        })]).key("live-ask"));
    }
    let idle = if b.typed.focused { "Return says what it would do. The pages are made up." } else { "Click the bar and type. The pages are made up: Return only says what it would do." };
    let said = match &b.said {
        Some(words) => Notice::new(l, words).width(420.0).view(None),
        None => text(idle).font(l.fixed(13.0, 400.0)).color(l.muted_foreground).wrap().max_w_full(),
    };
    // A press beside a row leaves the keys in the field without blurring on pointer_down.
    let keep = |e: El| e.preserve_focus_on_press(true).cursor(rune::Cursor::Default).on_press(|_: &mut Docs, tx: &mut Tx| tx.focus("live-bar", false));
    keep(col()).w_full().h(HEIGHT).items_center()
        // In the page, not over it.
        .child(keep(card.view()).role("group"))
        .child(col().key("live-said").role("status").w_full().items_center().mt(14.0).child(said))
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashSet, VecDeque};

    fn after(b: &LiveBar, step: usize) -> LiveBar {
        let mut n = LiveBar { typed: b.typed.clone(), scope: b.scope.clone(), carried: b.carried.clone(), said: b.said.clone(), ..*b };
        let keys = [Key::Down, Key::Up, Key::Right, Key::Left, Key::Enter, Key::Escape, Key::Backspace];
        match step {
            0..7 => {
                n.key(&KeyEvent { key: keys[step].clone(), mods: Mods::default() });
            }
            7 => {
                n.key(&KeyEvent { key: Key::Enter, mods: Mods { alt: true, ..Default::default() } });
            }
            // A letter, a word that finds nothing in a scope, and all of it deleted.
            _ => {
                let words = ["z", "italy", "zzzz", ""][step - 8];
                n.typed = TextEdit::new(words);
                n.changed();
            }
        }
        n
    }
    const STEPS: usize = 12;

    type Seen = (String, String, String, Option<usize>, bool, bool, Option<String>);

    fn state(b: &LiveBar) -> Seen {
        (b.typed.text.clone(), format!("{:?}", b.scope), b.carried.clone(), b.sel, b.agent, b.deleted, b.said.clone())
    }

    /// Every state that these keys and words can reach in 4 steps from each of the page's five.
    fn reachable() -> Vec<LiveBar> {
        let (mut seen, mut all, mut next) = (HashSet::new(), Vec::new(), VecDeque::new());
        for (show, _) in SHOWS {
            let mut b = LiveBar::default();
            b.show(show);
            assert_eq!(b.shown(), Some(show));
            // Return works at once: on the best match, or on the most recent tab, past the buttons.
            let rows = b.rows();
            assert_eq!(b.selected(&rows), (show != Show::Agent).then_some(rows.buttons()), "{show:?}");
            next.push_back((b, 0));
        }
        while let Some((b, depth)) = next.pop_front() {
            if !seen.insert(state(&b)) {
                continue;
            }
            if depth < 4 {
                next.extend((0..STEPS).map(|k| (after(&b, k), depth + 1)));
            }
            all.push(b);
        }
        assert!(all.len() > 300, "{} states", all.len());
        all
    }

    #[test]
    fn return_opens_the_address_the_field_offers() {
        let mut b = LiveBar::default();
        b.typed = TextEdit::new("git");
        b.changed();
        assert_eq!(b.completion().map(|c| c.host).as_deref(), Some("github.com"));
        assert_eq!(after(&b, 4).said.as_deref(), Some("Would open “github.com”"));
        b.typed = TextEdit::new("e");
        b.changed();
        let Rows::Found(found) = b.rows() else { panic!("no scope") };
        assert!(found.iter().all(|it| it.target != Target::Action(Action::EndPrivate)), "nothing private to end");
    }

    #[test]
    fn a_task_typed_after_a_press_on_the_agents_line_is_handed_over() {
        let mut b = LiveBar { agent: true, asking: true, ..LiveBar::default() };
        b.typed = TextEdit::new("book a hut");
        b.changed();
        assert_eq!(after(&b, 4).said.as_deref(), Some("Would ask your agent: “book a hut”"));
        assert!(!after(&after(&b, 5), 8).agent, "Escape starts again");
        assert!(after(&after(&b, 0), 4).said.is_some_and(|w| w.starts_with("Would search")), "the arrows go back to the rows");
    }

    #[test]
    fn the_live_bar_always_points_at_a_row_and_escape_empties_it() {
        for b in reachable() {
            let at = state(&b);
            let rows = b.rows();
            assert_eq!(b.selected(&rows).is_some(), rows.len() > 0 && !b.agent, "{at:?}: a row has the selection whenever there is one");
            assert!(b.selected(&rows).is_none_or(|s| s < rows.len()), "{at:?}");
            // Down then Up comes back, past the line of buttons and round both ends.
            if let Some(s) = b.selected(&rows).filter(|s| *s >= rows.buttons()) {
                assert_eq!(after(&after(&b, 0), 1).selected(&rows), Some(s), "{at:?}: down, up");
                assert_eq!(after(&after(&b, 1), 0).selected(&rows), Some(s), "{at:?}: up, down");
            }
            // Return says something exactly when it runs a row or hands over words.
            let ran = after(&b, 4);
            if rows.len() == 0 && !b.agent {
                assert_eq!(ran.said, None, "{at:?}: nothing to run");
            }
            // Escape goes back one scope at a time, two at the most, then clears: it always ends.
            let mut e = after(&b, 5);
            for _ in 0..3 {
                e = after(&e, 5);
            }
            assert_eq!((e.scope.is_none(), e.typed.text.as_str(), e.said.is_none()), (true, "", true), "{at:?}: escape leads out");
        }
    }
}
