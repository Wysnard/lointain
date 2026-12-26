//! The sidebar to use, on its own page: `lointain_ui::sidebar` drawn over made-up Spaces, tabs and
//! folders. What a press does is the browser's own model (`lointain_core::Browser`), so closing a
//! kept tab, keeping one or changing Space ends as it does in the browser. The page beside it only
//! says which tab is on screen. With the keys in it, its rows are walked as in the browser
//! (`crates/app/src/sidebar_keys.rs`); Tab goes on to the page, so nobody is held here.
//! Not here: dragging, the menus, splits, ⌘ itself (a page is not told of it, so a button stands in), and what needs the real browser (downloads, extensions).

use lointain_core::model::SpaceColor;
use lointain_core::{Browser, Folder, FolderId, Section, Space, TabId, TabKind, url};
use lointain_ui::button::IconButton;
use lointain_ui::horizontal_list::{Fit, HorizontalList, ListScroll};
use lointain_ui::sidebar::{self, RowFill, Sidebar, TitleInk};
use lointain_ui::{Look, icons};
use rune::{Cursor, El, Icon, Key, KeyEvent, Tx, col, el, row, spacer, text};

use crate::Docs;
use crate::parts::Width;

/// How tall the window around it is: with many tabs, its list scrolls.
const HEIGHT: f32 = 640.0;

/// A row the keys can be on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Row {
    Tab(TabId),
    Folder(FolderId),
}

impl Row {
    fn key(self) -> String {
        match self {
            Row::Tab(t) => format!("side-tab-{}", t.0),
            Row::Folder(f) => format!("side-folder-{}", f.0),
        }
    }
}

/// The Spaces and tabs in it, and what the pointer is on.
pub struct LiveSide {
    b: Browser,
    asleep: Vec<TabId>,
    tab: Option<TabId>,
    folder: Option<FolderId>,
    /// The row the keys are on, while the sidebar has them.
    keys: Option<Row>,
    /// Where the dots of the Spaces are scrolled.
    pub dots: ListScroll,
    /// Which of the page's buttons it came from, until something else is done.
    shown: Option<Show>,
    opened: usize,
}

/// What the page's buttons show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    Everyday,
    Empty,
    Many,
    Spaces,
    Numbers,
    Keys,
}

pub const SHOWS: [(Show, &str); 6] = [(Show::Everyday, "Everyday"), (Show::Empty, "New Space"), (Show::Many, "Many tabs"), (Show::Spaces, "Many Spaces"), (Show::Numbers, "While ⌘ is held"), (Show::Keys, "With the keys")];

/// What New tab opens, one after the other.
const NEXT: [(&str, &str); 3] =
    [("https://zoom.earth/", "Zoom Earth"), ("https://www.openstreetmap.org/", "OpenStreetMap"), ("https://docs.rs/", "Docs.rs")];

impl Default for LiveSide {
    fn default() -> LiveSide {
        let mut b = Browser::first_run(&["Personal".into(), "Italy trip".into(), "Reading".into()]);
        let (home, trip) = (b.spaces[0].id, b.spaces[1].id);
        for (i, c) in [(0, 0), (1, 2), (2, 4)] {
            let id = b.spaces[i].id;
            let _ = b.set_color(id, SpaceColor::Palette(c));
        }
        let mut open = |space, address: &str, title: &str| {
            let id = b.new_tab(space, address).expect("a made-up tab opens");
            b.tab_mut(id).expect("it is there").title = title.into();
            id
        };
        let pins = [open(home, "https://mail.example.com/", "Mail"), open(home, "https://calendar.example.com/", "Calendar"), open(home, "https://music.example.com/", "Music")];
        let news = open(home, "https://news.ycombinator.com/", "Hacker News");
        let recipes = [open(home, "https://example.com/risotto", "Mushroom risotto"), open(home, "https://example.com/focaccia", "Focaccia, slowly")];
        let tide = open(home, "https://en.wikipedia.org/wiki/Tide", "Tide");
        let book = open(home, "https://doc.rust-lang.org/book/", "The Rust Programming Language");
        let rust = open(home, "https://rust-lang.github.io/async-book/", "Rust async book");
        let huts = open(trip, "https://www.dolomiti.org/en/hiking", "Hiking in the Dolomites");
        open(trip, "https://www.trenitalia.com/en.html", "Trenitalia");
        for id in pins {
            b.pin(id).expect("it pins");
        }
        for id in [news, huts] {
            b.keep_tab(id).expect("it is kept");
        }
        b.create_folder(home, "Recipes", Section::Regular, &recipes).expect("a folder");
        for id in [pins[2], news] {
            let _ = b.close_page(id);
        }
        let _ = b.select_tab(huts);
        b.select_tab(rust).expect("it is there");
        debug_assert!(b.check().is_empty());
        LiveSide { b, asleep: vec![tide, book], tab: None, folder: None, keys: None, dots: ListScroll::default(), shown: Some(Show::Everyday), opened: 0 }
    }
}

impl LiveSide {
    pub fn show(&mut self, what: Show) {
        *self = LiveSide { shown: Some(what), ..LiveSide::default() };
        match what {
            Show::Everyday | Show::Numbers => {}
            Show::Keys => self.keys = self.b.current().active.map(Row::Tab),
            Show::Empty => {
                let last = self.b.spaces[2].id;
                let _ = self.b.switch_space(last);
            }
            Show::Spaces => {
                for (i, name) in ["Work", "Studio", "Kyoto", "Garden", "Music", "Writing", "Cooking"].into_iter().enumerate() {
                    let id = self.b.new_space_background(name);
                    let _ = self.b.set_color(id, SpaceColor::Palette((i * 2 + 1) % 8));
                }
            }
            Show::Many => {
                let on = self.b.current().active;
                for i in 1..=18 {
                    self.open(&format!("https://example.com/{i}"), &format!("Page {i}"));
                }
                if let Some(on) = on {
                    let _ = self.b.select_tab(on);
                }
            }
        }
    }

    pub fn shown(&self) -> Option<Show> {
        self.shown
    }

    fn open(&mut self, address: &str, title: &str) {
        let space = self.b.current().id;
        if let Ok(id) = self.b.new_tab(space, address) {
            self.b.tab_mut(id).expect("it was just made").title = title.into();
        }
    }

    fn select(&mut self, id: TabId) {
        self.asleep.retain(|t| *t != id);
        let _ = self.b.select_tab(id);
    }

    fn new_tab(&mut self) {
        let (address, title) = NEXT[self.opened % NEXT.len()];
        self.opened += 1;
        self.open(address, title);
    }

    /// The rows in view, from the top.
    fn rows(&self) -> Vec<Row> {
        let sp = self.b.current();
        let folder = |f: &Folder| {
            let tabs = if f.open { f.tabs.as_slice() } else { &[] };
            std::iter::once(Row::Folder(f.id)).chain(tabs.iter().map(|t| Row::Tab(*t))).collect::<Vec<_>>()
        };
        let mut all: Vec<Row> = sp.pinned.iter().chain(&sp.kept).map(|t| Row::Tab(*t)).collect();
        all.extend(sp.folders_in(Section::Kept).flat_map(folder));
        all.extend(sp.folders_in(Section::Regular).flat_map(folder));
        all.extend(sp.tabs.iter().map(|t| Row::Tab(*t)));
        all
    }

    /// Folds a folder or unfolds it.
    fn fold(&mut self, f: FolderId) {
        let space = self.b.current().id;
        let _ = self.b.toggle_folder(space, f);
    }

    /// K: keeps the row, or stops keeping it.
    fn keep(&mut self, r: Row) {
        let sp = self.b.current();
        let _ = match r {
            Row::Tab(t) if sp.tab_kind(t) == Some(TabKind::Kept) => self.b.release_tab(t),
            Row::Tab(t) => self.b.keep_tab(t),
            Row::Folder(f) => {
                let (space, kept) = (sp.id, sp.folder(f).is_some_and(|f| f.section == Section::Kept));
                self.b.convert_folder(space, f, if kept { Section::Regular } else { Section::Kept })
            }
        };
    }

    /// L: takes the row off the sidebar. The keys go to the row that takes its place.
    fn let_go(&mut self, r: Row) {
        let at = self.rows().iter().position(|x| *x == r).unwrap_or(0);
        let _ = match r {
            Row::Tab(t) => self.b.close_tab(t),
            Row::Folder(f) => {
                let space = self.b.current().id;
                self.b.remove_folder_and_tabs(space, f).map(drop)
            }
        };
        let left = self.rows();
        self.keys = left.get(at.min(left.len().saturating_sub(1))).copied();
    }

    /// Left and Right: a folder folds and unfolds, then the keys go out to its row or in to its
    /// first tab; among the tiles they go to the one beside.
    fn sideways(&mut self, r: Row, right: bool) {
        let sp = self.b.current();
        let to = match r {
            Row::Folder(f) => {
                let Some(folder) = sp.folder(f) else { return };
                if folder.open != right {
                    return self.fold(f);
                }
                folder.tabs.first().filter(|_| right).map(|t| Row::Tab(*t))
            }
            Row::Tab(t) => match sp.pinned.iter().position(|x| *x == t) {
                Some(i) => if right { sp.pinned.get(i + 1) } else { i.checked_sub(1).and_then(|i| sp.pinned.get(i)) }.map(|t| Row::Tab(*t)),
                None => sp.folder_of(t).filter(|_| !right).map(|f| Row::Folder(f.id)),
            },
        };
        self.keys = to.or(self.keys);
    }

    /// A key while the focus is in the sidebar. False leaves it to the page.
    fn key(&mut self, ev: &KeyEvent) -> bool {
        if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt {
            return false;
        }
        let all = self.rows();
        let moves = matches!(ev.key, Key::Down | Key::Up | Key::Home | Key::End);
        let Some(r) = self.keys.filter(|r| all.contains(r)) else {
            // The first arrow puts the keys on the tab on screen.
            if moves {
                self.keys = self.b.current().active.map(Row::Tab).filter(|r| all.contains(r)).or(all.first().copied());
            }
            return moves && self.keys.is_some();
        };
        let (at, last) = (all.iter().position(|x| *x == r).unwrap_or(0), all.len() - 1);
        match &ev.key {
            Key::Down => self.keys = Some(all[(at + 1).min(last)]),
            Key::Up => self.keys = Some(all[at.saturating_sub(1)]),
            Key::Home => self.keys = Some(all[0]),
            Key::End => self.keys = Some(all[last]),
            Key::Left | Key::Right => self.sideways(r, ev.key == Key::Right),
            Key::Escape => self.keys = None,
            Key::Enter => self.open_row(r),
            Key::Text(t) => match t.to_lowercase().as_str() {
                " " => self.open_row(r),
                "k" => self.keep(r),
                "l" => self.let_go(r),
                _ => return false,
            },
            _ => {
                // Tab, on its way out.
                self.keys = None;
                return false;
            }
        }
        true
    }

    /// Return: a tab opens and has the keys; a folder folds or unfolds.
    fn open_row(&mut self, r: Row) {
        match r {
            Row::Tab(t) => {
                self.select(t);
                self.keys = None;
            }
            Row::Folder(f) => self.fold(f),
        }
    }

    /// The key that goes to `id`: the browser counts the rows in view from the top, and ⌘9 is the
    /// last.
    fn number(&self, id: TabId) -> Option<String> {
        if self.shown != Some(Show::Numbers) {
            return None;
        }
        let sp = self.b.current();
        let rows: Vec<TabId> = sp.ordered().filter(|t| sp.folder_of(*t).is_none_or(|f| f.open)).collect();
        let at = rows.iter().position(|t| *t == id)?;
        match at {
            0..8 => Some(format!("⌘{}", at + 1)),
            _ if at + 1 == rows.len() => Some("⌘9".into()),
            _ => None,
        }
    }

    /// Asleep, which the tab on screen never is.
    fn asleep(&self, id: TabId) -> bool {
        self.asleep.contains(&id) && self.b.current().active != Some(id)
    }

    /// No page is running behind it.
    fn resting(&self, id: TabId) -> bool {
        self.asleep(id) || self.b.tab(id).is_some_and(|t| !t.open)
    }
}

// ---- How it is drawn ----------------------------------------------------------------------------

fn side(s: &mut Docs) -> &mut LiveSide {
    &mut s.play.side_bar
}

/// The key, and the focus on the row it led to.
fn on_key(s: &mut Docs, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let v = side(s);
    let had = v.keys.is_some();
    if !v.key(ev) {
        if had && v.keys.is_none() {
            tx.instant();
        }
        return false;
    }
    // Walking the rows is still "With the keys"; anything else is a state of its own.
    v.shown = v.shown.filter(|s| *s == Show::Keys && v.keys.is_some());
    match v.keys {
        Some(r) => {
            tx.scroll_into_view(r.key());
            tx.focus(r.key(), false);
        }
        None => tx.blur(),
    }
    tx.instant();
    true
}

/// Puts the keys in it, on the row `Show::Keys` chose.
pub fn focus(v: &LiveSide, tx: &mut Tx) {
    if let Some(r) = v.keys {
        tx.focus(r.key(), false);
    }
}

/// What the keys at the foot do to `r`, in the browser's words.
fn legend(v: &LiveSide, l: &Look, r: Row) -> El {
    let sp = v.b.current();
    let kind = match r {
        Row::Tab(t) => sp.tab_kind(t),
        Row::Folder(_) => None,
    };
    let (open, kept) = match r {
        Row::Folder(f) => sp.folder(f).map_or(("Open", false), |f| (if f.open { "Collapse" } else { "Expand" }, f.section == Section::Kept)),
        Row::Tab(_) => ("Open", kind == Some(TabKind::Kept)),
    };
    let hint = |k: &str, w: &str| sidebar::key_hint(l, k, w);
    sidebar::keys_foot(l, vec![
        vec![hint("↑↓", "Move"), hint("↵", open), hint("esc", "Page")],
        vec![hint("K", if kept { "Stop keeping" } else { "Keep" }), hint("L", if kind == Some(TabKind::Regular) { "Close" } else { "Let go" })],
    ])
    .key("side-keys")
    .role("group")
    .label("Sidebar keys")
}

fn on_tab(id: TabId) -> impl Fn(&mut Docs, bool, &mut Tx) + 'static {
    move |s, inside, _| {
        let now = &mut side(s).tab;
        if inside {
            *now = Some(id);
        } else if *now == Some(id) {
            *now = None;
        }
    }
}

/// A button of a row: it takes the press, and says what it does.
fn does(e: El, key: String, name: &str, f: impl Fn(&mut LiveSide) + 'static) -> El {
    e.key(key).role("button").label(name.to_string()).focusable(true).press_on_return().cursor(Cursor::Pointer).on_press(move |s: &mut Docs, _: &mut Tx| {
        (side(s).keys, side(s).shown) = (None, None);
        f(side(s));
    })
}

/// A row or a tile that opens its tab, lit while the keys are on it.
fn opens(e: El, v: &LiveSide, l: &Look, id: TabId, said: String) -> El {
    let on = v.b.current().active == Some(id);
    let e = if v.keys == Some(Row::Tab(id)) { sidebar::keys_on(e, l, on) } else { e };
    let e = does(e, Row::Tab(id).key(), &said, move |v| v.select(id)).role("tab").focus_ring(0.0, 0.0, l.accent.alpha(0.0));
    e.checked(on).on_hover_change(on_tab(id))
}

fn page_icon(l: &Look, colour: rune::Color, size: f32, resting: bool) -> El {
    let e = sidebar::page_icon(l, &icons::GLOBE, colour, size);
    if resting { e.opacity(0.48) } else { e }
}

fn tile(v: &LiveSide, l: &Look, id: TabId) -> El {
    let sp = v.b.current();
    let (on, resting) = (sp.active == Some(id), v.resting(id));
    let name = v.b.tab(id).map(|t| t.label()).unwrap_or_default();
    let mut t = sidebar::pin_tile(row().center().child(page_icon(l, l.space, 20.0, resting)), l, l.t.radius.control, resting);
    t = if on { sidebar::pin_active(t, l, None) } else { t.hover_fill(sidebar::pin_hover(l)) };
    if let Some(keys) = v.number(id) {
        t = t.child(sidebar::pin_number(l, &keys));
    }
    if v.tab == Some(id) && v.b.tab(id).is_some_and(|t| t.open) {
        t = t.child(does(sidebar::pin_close(l), format!("side-close-{}", id.0), &format!("Close {name}"), move |v| {
            let _ = v.b.close_page(id);
        }));
    }
    sidebar::pin_cell(opens(t, v, l, id, name))
}

fn tab(v: &LiveSide, l: &Look, id: TabId, first: bool, nested: bool) -> Option<El> {
    let (t, sp) = (v.b.tab(id)?, v.b.current());
    let (on, kept, resting, lit) = (sp.active == Some(id), sp.is_preserved(id), v.resting(id), v.tab == Some(id));
    let name = t.label();
    let mark = if kept {
        let m = sidebar::mark_button(l, sidebar::kept_glyph(l, sidebar::glyph_ink(l), lit, resting)).hover_group();
        does(m, format!("side-mark-{}", id.0), &format!("Stop keeping {name}"), move |v| {
            let _ = v.b.release_tab(id);
        })
    } else if lit {
        does(sidebar::mark_button(l, sidebar::keep_glyph(l)).hover_group(), format!("side-mark-{}", id.0), &format!("Keep {name}"), move |v| {
            let _ = v.b.keep_tab(id);
        })
    } else {
        sidebar::mark_spacer()
    };
    let ink = match () {
        _ if resting => TitleInk::Dim,
        _ if on || lit && !l.dark => TitleInk::Strong,
        _ => TitleInk::Rest,
    };
    let mut r = sidebar::tab_row(l.t.layout.row_height, l.t.radius.control)
        .child(mark)
        .child(sidebar::tab_body(page_icon(l, l.space, 16.0, resting), name.clone(), sidebar::title_font(l, on), sidebar::title_ink(l, ink)));
    r = sidebar::tab_row_fill(r, l, if on { RowFill::Active } else { RowFill::Rest });
    if let Some(keys) = v.number(id) {
        r = r.child(sidebar::tab_number(l, &keys));
    } else if t.open && (on || lit) {
        let glyph = if kept { &icons::MINUS } else { &icons::CLOSE };
        r = r.child(does(sidebar::close_button(l, glyph, !lit), format!("side-close-{}", id.0), &format!("Close {name}"), move |v| {
            let _ = v.b.close_page(id);
        }));
    }
    let said = if v.asleep(id) { format!("{name}, asleep") } else { name };
    Some(sidebar::tab_cell(opens(r, v, l, id, said), first, nested).key(format!("side-cell-{}", id.0)))
}

fn folder(v: &LiveSide, l: &Look, sp: &Space, f: &Folder) -> El {
    let (id, lit) = (f.id, v.folder == Some(f.id));
    let own = f.color.as_ref().map(|_| lointain_ui::color(f.color(sp, &l.t)));
    let mut r = sidebar::tab_row(l.t.layout.row_height, l.t.radius.control).child(sidebar::folder_body(l, f.name.clone(), own, f.open, lit));
    if !f.open && !f.tabs.is_empty() {
        let shown = sidebar::peek_shown(&f.name, f.tabs.len(), l.t.layout.sidebar_width - 2.0 * sidebar::PAD);
        let pages = f.tabs[..shown].iter().map(|t| sidebar::page_letter(l, &v.b.tab(*t).map(|t| t.label()).unwrap_or_default(), l.space, sidebar::PEEK_ICON)).collect();
        r = r.child(sidebar::folder_peek(l, pages, f.tabs.len() - shown));
    }
    let mut r = sidebar::tab_row_fill(r, l, RowFill::Rest);
    if v.keys == Some(Row::Folder(id)) {
        r = sidebar::keys_on(r, l, false);
    }
    let r = does(r, Row::Folder(id).key(), &f.name, move |v| v.fold(id)).focus_ring(0.0, 0.0, l.accent.alpha(0.0));
    let r = r.expanded(f.open).on_hover_change(move |s: &mut Docs, inside: bool, _: &mut Tx| {
        let now = &mut side(s).folder;
        if inside {
            *now = Some(id);
        } else if *now == Some(id) {
            *now = None;
        }
    });
    let block = col().key(format!("side-block-{}", id.0)).w_full().child(sidebar::tab_cell(r, false, false));
    match (f.open, f.tabs.is_empty()) {
        (false, _) => block,
        (true, true) => block.child(sidebar::folder_empty(l, false)),
        (true, false) => block.child(sidebar::folder_tabs(l, f.tabs.iter().filter_map(|t| tab(v, l, *t, false, true)).collect(), own)),
    }
}

/// The Space's own part: what the browser's sidebar lists, in its order.
fn space(v: &LiveSide, l: &Look) -> El {
    let sp = v.b.current();
    let mut pane = sidebar::space_pane().key("side-space").child(sidebar::space_title(l, l.space).child(sidebar::space_name(l, &sp.name)));
    if !sp.pinned.is_empty() {
        pane = pane.child(sidebar::pins(l.t.layout.sidebar_width).children(sp.pinned.iter().map(|t| tile(v, l, *t)).collect::<Vec<_>>()));
    }
    let folders = |section| sp.folders_in(section).map(|f| folder(v, l, sp, f)).collect::<Vec<_>>();
    let mut list = sidebar::list().key("side-list");
    if sp.has_kept_content() {
        if !sp.pinned.is_empty() {
            list = list.child(sidebar::rule(l).shrink_by(0.0));
        }
        let kept = sp.kept.iter().filter_map(|t| tab(v, l, *t, false, false)).chain(folders(Section::Kept)).collect::<Vec<_>>();
        list = list.child(col().w_full().shrink_by(0.0).children(kept));
    }
    let new = does(sidebar::new_tab(l, l.t.layout.row_height, l.t.radius.control, "⌘T"), "side-new-tab".into(), "New tab", LiveSide::new_tab);
    list = list.child(sidebar::rule(l).shrink_by(0.0)).child(new.shrink_by(0.0));
    let regular = folders(Section::Regular);
    if !regular.is_empty() {
        list = list.child(col().w_full().shrink_by(0.0).children(regular));
    }
    let loose = sp.tabs.iter().enumerate().filter_map(|(i, t)| tab(v, l, *t, i == 0, false)).collect::<Vec<_>>();
    pane.child(list.child(col().w_full().shrink_by(0.0).children(loose)))
}

/// The dots there is room for beside the three buttons. With arrows they stand closer.
fn dots_fit(v: &LiveSide) -> Fit {
    const ROOM: f32 = 160.0;
    let (n, side) = (v.b.spaces.len(), sidebar::SPACE_SIDE);
    let all = Fit::within(n, ROOM, side, 4.0);
    if all.overflows() { Fit::with_arrows(n, ROOM, side, 0.0) } else { all }
}

fn foot(v: &LiveSide, l: &Look) -> El {
    if let Some(r) = v.keys {
        return legend(v, l, r);
    }
    let dots = v.b.spaces.iter().map(|sp| {
        let (id, on, c) = (sp.id, sp.id == v.b.active_space, l.space_of(sp));
        let dot = sidebar::space_dot(l, c, on, false);
        let dot = if on { sidebar::space_ring(sidebar::ring_ink(l, c), 20.0).child(dot) } else { dot };
        let b = does(sidebar::space_button(dot).hover_fill(sidebar::space_hover(l)), format!("side-go-{}", id.0), &format!("Space {}", sp.name), move |v| {
            let _ = v.b.switch_space(id);
        });
        b.checked(on)
    });
    let here = v.b.spaces.iter().position(|sp| sp.id == v.b.active_space);
    let dots = HorizontalList::new(l, "side-dots", "Spaces", dots_fit(v), &v.dots).items(dots).here(here, sidebar::ring_ink(l, l.space)).on_move(|s: &mut Docs, what, tx| {
        let v = side(s);
        v.dots.go(dots_fit(v), what, false, tx)
    });
    let rest = [(&icons::PLUS, "New space"), (&icons::PALETTE, "Colour and transparency"), (&icons::SETTINGS, "Settings")];
    sidebar::foot().key("side-foot").child(dots).child(spacer()).child(only_drawn(l, row().center_y(), &rest, 24.0))
}

/// Buttons with nothing to do here: they only show where they go.
fn only_drawn(l: &Look, line: El, buttons: &[(&'static Icon, &str)], w: f32) -> El {
    buttons
        .iter()
        .fold(line, |t, (glyph, name)| t.child(IconButton::new(l, glyph, *name).disabled(true).press(|_: &mut Docs, _: &mut Tx| {}).focusable(false).w(w)))
        .a11y_hidden()
}

fn toolbar(l: &Look) -> El {
    only_drawn(l, sidebar::toolbar(true), &[(&icons::SIDEBAR, "Hide sidebar"), (&icons::BACK, "Back"), (&icons::FORWARD, "Forward"), (&icons::RELOAD, "Reload")], 28.0)
}

/// A window with the sidebar in it, and the page on screen beside it where there is room.
pub fn view(v: &LiveSide, l: &Look, w: Width) -> El {
    let sp = v.b.current();
    // The whole window takes the colour of the Space.
    let l = &Look::new(&l.t, sp.color(&l.t));
    let page = v.b.active_tab();
    let shown = page.map(|t| url::host(&t.url).unwrap_or_else(|| t.url.clone()));
    let address = match &shown {
        Some(host) => sidebar::address(l, l.t.radius.control, true, false)
            .child(sidebar::site_button(l, l.t.radius.control, sidebar::address_icon(l, &icons::LOCK), false))
            .child(sidebar::address_words(l, host, true)),
        None => sidebar::address(l, l.t.radius.control, false, false)
            .child(sidebar::address_icon(l, &icons::SEARCH))
            .child(sidebar::address_words(l, "Search or type a URL", false)),
    };
    let lights = row().pin(Some(14.0), Some(13.0), None, None).gap(8.0).children((0..3).map(|_| el().size(12.0, 12.0).radius(6.0).fill(l.ink.alpha(0.14))).collect::<Vec<_>>()).a11y_hidden();
    let bar = Sidebar::new(l).toolbar(toolbar(l)).address(address.key("side-address")).space(space(v, l)).foot(foot(v, l)).over(Some(lights)).view().key("side").shrink_by(0.0).on_key(on_key);
    let window = row().key("side-window").h(HEIGHT).radius(12.0).clip_rounded(12.0).fill(l.frame).border(1.0, l.line);
    if matches!(w, Width::Phone) {
        return window.child(bar);
    }
    let kind = page.and_then(|t| sp.tab_kind(t.id)).map(|k| match k {
        TabKind::Pinned => "Pinned: closing it keeps its tile.",
        TabKind::Kept => "Kept: closing it keeps its row.",
        TabKind::Regular => "Closing it takes it off the list.",
    });
    let words = match page {
        Some(t) => col().items_center().gap(6.0).child(text(t.label()).key("side-page").font(l.font(18.0, 600.0)).color(l.ink).wrap().align(rune::Align::Center).max_w_full()).child(text(kind.unwrap_or_default()).font(l.font(13.0, 400.0)).color(l.muted).wrap().align(rune::Align::Center).max_w_full()),
        None => col().items_center().child(text("No page is open in this Space.").key("side-page").font(l.font(13.0, 400.0)).color(l.muted)),
    };
    let card = col().w(0.0).grow(1.0).min_w(0.0).h_full().padding(20.0).center().radius(10.0).fill(l.page).role("status").child(words);
    window.w_full().child(bar).child(row().w(0.0).grow(1.0).min_w(0.0).h_full().py(8.0).pr(8.0).child(card))
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// 400 presses at random, of everything the page lets a person do: the model stays whole, and
    /// a tab is on screen whenever one is open.
    #[test]
    fn whatever_is_pressed_the_sidebar_stays_whole() {
        for (show, _) in SHOWS {
            let mut v = LiveSide::default();
            v.show(show);
            let mut seed = 7u64;
            for step in 0..400 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let pick = (seed >> 33) as usize;
                let tabs: Vec<TabId> = v.b.current().ordered().collect();
                match (pick % 7, tabs.get(pick / 7 % tabs.len().max(1)).copied()) {
                    (0, Some(t)) => v.select(t),
                    (1, Some(t)) => drop(v.b.close_page(t)),
                    (2, Some(t)) => drop(v.b.keep_tab(t)),
                    (3, Some(t)) => drop(v.b.release_tab(t)),
                    (4, _) => v.new_tab(),
                    (5, _) => {
                        let id = v.b.spaces[pick / 7 % 3].id;
                        let _ = v.b.switch_space(id);
                    }
                    _ => {
                        let sp = v.b.current();
                        if let Some((space, f)) = sp.folders.first().map(|f| (sp.id, f.id)) {
                            let _ = v.b.toggle_folder(space, f);
                        }
                    }
                }
                assert_eq!(v.b.check(), Vec::<String>::new(), "{show:?}, step {step}");
                let on = v.b.current().active;
                assert!(on.is_none_or(|t| v.b.tab(t).is_some_and(|t| t.open)), "{show:?}, step {step}: the page on screen is open");
                assert!(on.is_none_or(|t| !v.resting(t)), "{show:?}, step {step}: the page on screen is never asleep");
            }
        }
    }

    #[test]
    fn closing_a_tab_wakes_the_one_that_takes_its_place() {
        let mut v = LiveSide::default();
        let _ = v.b.close_page(v.b.current().active.expect("a tab is on screen"));
        let on = v.b.current().active.expect("the next one is");
        assert!(v.asleep.contains(&on) && !v.resting(on), "it was asleep, and is drawn awake");
    }

    /// Every state the keys can reach from each of the page's five, four keys deep.
    #[test]
    fn the_keys_always_have_a_row_and_lead_out() {
        let keys = [Key::Down, Key::Up, Key::Left, Key::Right, Key::Enter, Key::Text("k".into()), Key::Text("l".into()), Key::Home, Key::End];
        let press = |v: &mut LiveSide, key: &Key| v.key(&KeyEvent { key: key.clone(), mods: Default::default() });
        for (show, _) in SHOWS {
            for start in 0..keys.len().pow(4) {
                let mut v = LiveSide::default();
                v.show(show);
                let mut n = start;
                for _ in 0..4 {
                    press(&mut v, &keys[n % keys.len()]);
                    n /= keys.len();
                    assert!(v.keys.is_none_or(|r| v.rows().contains(&r)), "{show:?} {start}: the keys are on a row that is there");
                }
                assert!(v.b.check().is_empty(), "{show:?} {start}");
                press(&mut v, &Key::Escape);
                assert_eq!(v.keys, None, "{show:?} {start}: Escape leads out");
            }
        }
    }

    #[test]
    fn each_tab_in_view_has_the_key_that_goes_to_it() {
        let mut v = LiveSide::default();
        assert!(v.b.current().ordered().all(|t| v.number(t).is_none()), "no number until ⌘ is held");
        v.show(Show::Numbers);
        let keys: Vec<String> = v.b.current().ordered().filter_map(|t| v.number(t)).collect();
        assert_eq!(keys, (1..=9).map(|n| format!("⌘{n}")).collect::<Vec<_>>());
        v.show(Show::Many);
        v.shown = Some(Show::Numbers);
        let last = v.b.current().ordered().last().unwrap();
        assert_eq!((v.number(last).as_deref(), v.b.current().ordered().filter(|t| v.number(*t).is_some()).count()), (Some("⌘9"), 9));
    }
}
