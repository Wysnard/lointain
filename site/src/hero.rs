//! The hero: the claim and a mock Lointain window whose command bar opens, types and picks a
//! result on rune-motion springs. The results come from the browser's own ranker
//! (`lointain_core::commands::rank`) over a demo session, so the bar shows what the app would.
//! Under reduced motion, and in the static export, it rests open on its first query.

use lointain_core::Browser;
use lointain_core::commands::{HistoryEntry, Item, Kind, Sources, rank};
use rune::{Cx, El, Span, Tx, col, el, rich, row, text};
use rune_motion::{Animated, Spring};

use crate::State;
use crate::look::{Bp, Look, MEASURE};
use crate::script::{self, Beat};
use crate::ui::{Button, button};

/// Result rows the bar shows.
const ROWS: usize = 5;

/// A demo session: Lointain's first run with a few tabs and some history.
pub struct Demo {
    pub browser: Browser,
    pub history: Vec<HistoryEntry>,
}

impl Demo {
    pub fn new() -> Demo {
        let mut browser = Browser::first_run(&["Personal".into(), "Work".into()]);
        let space = browser.current().id;
        for url in ["https://www.gnu.org/", "https://github.com/anomalyco/rune", "https://news.ycombinator.com/"] {
            let _ = browser.new_tab(space, url);
        }
        let titles = ["GNU Operating System", "anomalyco/rune: a Rust UI framework", "Hacker News"];
        let ids: Vec<_> = browser.current().ordered().collect();
        for (id, title) in ids.into_iter().zip(titles) {
            if let Some(tab) = browser.tab_mut(id) {
                tab.title = title.into();
            }
        }
        let history = vec![
            HistoryEntry { url: "https://www.gnu.org/software/emacs/".into(), title: "GNU Emacs".into(), visits: 12, last: 3 },
            HistoryEntry { url: "https://www.gnu.org/philosophy/".into(), title: "Philosophy of the GNU Project".into(), visits: 4, last: 2 },
            HistoryEntry { url: "https://zoom.earth/".into(), title: "Zoom Earth".into(), visits: 2, last: 1 },
        ];
        Demo { browser, history }
    }

    pub fn rank(&self, query: &str) -> Vec<Item> {
        let src = Sources {
            browser: &self.browser,
            history: &self.history,
            mods: &[],
            search_template: "https://duckduckgo.com/?q={}",
            search_name: "DuckDuckGo",
        };
        let mut items = rank(query, &src);
        items.truncate(ROWS);
        items
    }
}

/// The bar's springs and where the script is.
pub struct Bar {
    pub beat: Beat,
    open: Animated<f32>,
    sel: Animated<f32>,
    /// When the script started, on the frame clock; `None` until the first poll after it plays.
    start: Option<f64>,
    pub playing: bool,
    /// What the page card shows: the last result chosen.
    pub page: String,
    /// The frame clock's last reading.
    pub now: f64,
}

impl Default for Bar {
    fn default() -> Bar {
        Bar { beat: Beat::rest(), open: Animated::new(1.0), sel: Animated::new(0.0), start: None, playing: false, page: "New tab".into(), now: 0.0 }
    }
}

impl Bar {
    fn open_spring(look: &Look) -> Spring {
        // The theme's own bar timing, with a touch of bounce.
        Spring::new(look.t.motion.bar.max(0.05), 0.12)
    }

    /// The hero came into view or left it. Plays only when motion is allowed.
    pub fn visible(&mut self, on: bool, reduced: bool) {
        if on && !reduced {
            if !self.playing {
                self.playing = true;
                self.start = None;
            }
        } else if self.playing {
            self.stop();
        }
    }

    /// Back to rest at once: what reduced motion shows.
    pub fn stop(&mut self) {
        self.playing = false;
        self.start = None;
        self.beat = Beat::rest();
        self.open.set(1.0);
        self.sel.set(0.0);
    }

    /// Steps the script to `t`. Returns (changed, moving, next wake in seconds).
    pub fn tick(&mut self, t: f64, demo: &Demo, look: &Look) -> (bool, bool, Option<f64>) {
        self.now = t;
        if !self.playing {
            return (false, false, None);
        }
        let start = *self.start.get_or_insert(t);
        let local = t - start;
        let beat = script::beat(local);
        let mut changed = false;
        if beat != self.beat {
            if beat.open != self.beat.open {
                self.open.animate_to(if beat.open { 1.0 } else { 0.0 }, Bar::open_spring(look), t);
            }
            if beat.sel != self.beat.sel {
                self.sel.animate_to(beat.sel as f32, Spring::new(0.22, 0.0), t);
            }
            if beat.chosen && !self.beat.chosen {
                if let Some(item) = demo.rank(&beat.text()).get(beat.sel) {
                    self.page = item.title.clone();
                }
            }
            self.beat = beat;
            changed = true;
        }
        let moving = !self.open.is_settled(t) || !self.sel.is_settled(t);
        let wait = if moving { 0.0 } else { (script::next_change(local) - local).max(0.0) };
        (changed || moving, moving, Some(wait))
    }

    fn open_now(&self) -> f32 {
        self.open.sample(self.now).clamp(0.0, 1.2)
    }
    fn sel_now(&self) -> f32 {
        self.sel.sample(self.now)
    }
}

/// `title` with the ranker's hit letters in ink and the rest muted.
fn hit_text(item: &Item, look: &Look) -> El {
    // Runs of adjacent hit letters as one span each, so the export writes "Zoom", not Z-o-o-m.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, (at, ch)) in item.title.char_indices().enumerate() {
        if item.hits.contains(&i) {
            match runs.last_mut() {
                Some(run) if run.1 == at => run.1 = at + ch.len_utf8(),
                _ => runs.push((at, at + ch.len_utf8())),
            }
        }
    }
    let spans = runs.into_iter().map(|(a, b)| Span::new(a, b).color(look.ink)).collect();
    rich(item.title.clone(), spans).font(look.ui()).color(look.muted).grow(1.0).min_w(0.0)
}

fn kind_mark(item: &Item, look: &Look, i: usize) -> El {
    let (glyph, tint) = match item.kind {
        Kind::Tab => ("◐", look.space(0)),
        Kind::Open => ("↗", look.space(4)),
        Kind::Search => ("↗", look.space(4)),
        Kind::History => ("↺", look.space(2)),
        Kind::Command => ("⌘", look.accent),
        Kind::Space => ("●", look.space(1)),
    };
    el().key(format!("mark-{i}")).size(20.0, 20.0).radius(6.0).fill(tint.alpha(0.16)).center()
        .child(text(glyph).font(look.small()).color(tint))
}

/// The command bar over the window: input, then ranked rows with a springing highlight.
fn bar(s: &State, look: &Look, width: f32) -> El {
    let b = &s.bar;
    let query = b.beat.text();
    let items = s.demo.rank(&query);
    let row_h = look.t.layout.row_height;
    let open = b.open_now();
    let input = row().key("bar-input").w_full().h(48.0).px(16.0).gap(10.0).center_y()
        .child(text("›").font(look.ui_strong()).color(look.accent))
        .child(if query.is_empty() {
            text("Search, open a tab or run a command").key("bar-text").font(look.ui()).color(look.muted)
        } else {
            text(query.clone()).key("bar-text").font(look.ui_strong()).color(look.ink)
        })
        .child(el().key("caret").size(1.5, 18.0).fill(look.accent).ml(-8.0));
    let mut rows = col().key("bar-rows").w_full().py(6.0);
    let sel_y = 6.0 + b.sel_now() * row_h;
    rows = rows.child(
        el().key("bar-sel").w(width - 12.0).h(row_h).radius(look.t.radius.control)
            .fill(if b.beat.chosen { look.accent.alpha(0.28) } else { look.ink.alpha(0.07) })
            .absolute(6.0, sel_y)
            .opacity(if items.is_empty() { 0.0 } else { 1.0 }),
    );
    for i in 0..ROWS {
        let r = row().key(format!("row-{i}")).w_full().h(row_h).px(12.0).gap(10.0).center_y();
        rows = rows.child(match items.get(i) {
            Some(item) => r
                .child(kind_mark(item, look, i))
                .child(hit_text(item, look))
                .child(text(item.subtitle.clone()).font(look.small()).color(look.muted.alpha(0.8))),
            None => r,
        });
    }
    col().key("bar").w(width).fill(look.surface).radius(look.t.radius.bar).clip_rounded(look.t.radius.bar)
        .border(look.t.borders.bar.width, look.bar_edge)
        .shadow(look.t.shadows.bar.y * open.min(1.0), look.t.shadows.bar.blur, look.bar_shadow)
        .opacity(open.min(1.0))
        .scale(0.96 + 0.04 * open)
        .offset(0.0, -12.0 * (1.0 - open))
        .instant_changes()
        .child(input)
        .child(el().key("bar-line").w_full().h(1.0).fill(look.line))
        .child(rows)
}

/// A sidebar row: a tab, the active one raised.
fn tab_row(key: String, title: &str, active: bool, dot: rune::Color, look: &Look) -> El {
    let r = row().key(key).w_full().h(look.t.layout.row_height - 4.0).px(10.0).gap(8.0).center_y().radius(look.t.radius.control)
        .child(el().size(12.0, 12.0).radius(3.0).fill(dot.alpha(0.7)))
        .child(text(title.to_owned()).font(look.ui()).color(if active { look.ink } else { look.muted }).grow(1.0).min_w(0.0));
    if active { r.fill(look.ink.alpha(0.08)) } else { r }
}

/// The mock window: frame, sidebar with spaces and tabs, the page card and the bar over it.
fn window(s: &State, cx: &Cx<State>, look: &Look, bp: Bp) -> El {
    let w = cx.layout_size("window").map_or(640.0, |[w, _]| w);
    let h = if bp.phone() { 340.0 } else { 420.0 };
    let side_w = if bp.phone() { 116.0 } else { 196.0 };
    let gutter = look.t.layout.gutter;
    let b = &s.demo.browser;
    let space = b.current();
    let mut sidebar = col().key("side").w(side_w).min_w(side_w).clip_soft(0.0).h_full().pt(14.0).px(6.0).gap(2.0)
        .child(row().key("lights").gap(6.0).px(8.0).pb(14.0)
            .child(el().size(10.0, 10.0).radius(5.0).fill(look.muted.alpha(0.35)))
            .child(el().size(10.0, 10.0).radius(5.0).fill(look.muted.alpha(0.35)))
            .child(el().size(10.0, 10.0).radius(5.0).fill(look.muted.alpha(0.35))))
        .child(text(space.name.to_uppercase()).key("space-name").font(look.label()).color(look.muted).px(10.0).pb(6.0));
    let chosen = s.bar.page.clone();
    sidebar = sidebar.child(tab_row("tab-page".into(), &chosen, true, look.accent, look));
    for (i, id) in space.ordered().enumerate() {
        if let Some(tab) = b.tab(id) {
            sidebar = sidebar.child(tab_row(format!("tab-{i}"), &tab.title, false, look.space(i + 1), look));
        }
    }
    let mut spaces = row().key("spaces").gap(8.0).px(10.0).mt(12.0);
    for i in 0..look.t.spaces.len().min(5) {
        spaces = spaces.child(el().size(8.0, 8.0).radius(4.0).fill(if i == 0 { look.space(i) } else { look.space(i).alpha(0.35) }));
    }
    sidebar = sidebar.child(el().grow(1.0)).child(spaces.pb(14.0));
    let card = col().key("card").grow(1.0).min_w(0.0).h_full().fill(look.page).radius(look.t.radius.page)
        .border(look.t.borders.page.width, look.line)
        .shadow(look.t.shadows.page.y, look.t.shadows.page.blur, look.page_shadow)
        .padding(if bp.phone() { 18.0 } else { 28.0 }).gap(12.0)
        .child(text(chosen).key("card-title").font(bp.h2()).color(look.ink).wrap())
        .child(el().w_full().max_w(360.0).h(10.0).radius(5.0).fill(look.line))
        .child(el().w_full().max_w(300.0).h(10.0).radius(5.0).fill(look.line))
        .child(el().w_full().max_w(330.0).h(10.0).radius(5.0).fill(look.line))
        .child(el().key("card-media").w_full().grow(1.0).mt(8.0).radius(look.t.radius.control).fill(look.ink.alpha(0.04)));
    let bar_w = (w - 2.0 * gutter - 24.0).min(look.t.layout.bar_width * 0.7);
    let bar_x = ((w - bar_w) / 2.0).max(0.0);
    row().key("window").w_full().h(h).padding(gutter).fill(look.frame).radius(look.t.radius.page + gutter)
        .clip_rounded(look.t.radius.page + gutter)
        .border(1.0, look.line).shadow(30.0, 80.0, look.scrim)
        .role("image")
        .label("A Lointain window: a sidebar of tabs in the Personal space, a page, and the command bar ranking what is typed.")
        // The picture's words are the label; what it draws is not page text.
        .child(sidebar.a11y_hidden())
        .child(card.a11y_hidden())
        .child(bar(s, look, bar_w).absolute(bar_x, if bp.phone() { 40.0 } else { 56.0 }).a11y_hidden())
}

pub fn hero(s: &State, cx: &Cx<State>, look: &Look, bp: Bp) -> El {
    let reduced = cx.is_reduced_motion();
    let autoplay = s.autoplay;
    let words = col().key("hero-text").min_w(0.0)
        .child(text("PREVIEW · MACOS").key("eyebrow").font(look.label()).color(look.accent))
        .child(text("Type where you want to go.").key("hero-h").role("heading").level(1)
            .font(bp.h1()).color(look.ink).wrap().selectable(true).mt(16.0))
        .child(text("Lointain is a minimal browser for macOS that you drive from one command bar, for people who would rather type than click. Real Chromium draws the page, so sites and extensions work as they do anywhere. Next: an AI agent, a ⌘T away in the same bar.")
            .key("lede").font(bp.lede()).color(look.muted).wrap().selectable(true).max_w(MEASURE).mt(20.0))
        .child(row().key("actions").flex_wrap().gap(12.0).mt(32.0)
            .child(button("get", "Get the preview", "#download", Button::Primary, look))
            .child(button("tour", "See how it works", "#features", Button::Quiet, look)));
    let words = if bp.stack() { words.w_full() } else { words.w(440.0) };
    let shown = col().key("shown").grow(1.0).min_w(0.0).w_full()
        .on_visible(move |s: &mut State, on: bool, _tx: &mut Tx| s.bar.visible(on && autoplay, reduced))
        .child(window(s, cx, look, bp));
    let body = if bp.stack() { col().gap(48.0) } else { row().gap(56.0).center_y() };
    body.key("hero").w_full().pt(if bp.phone() { 32.0 } else { 72.0 }).pb(if bp.phone() { 72.0 } else { 120.0 })
        .child(words)
        .child(shown)
}
