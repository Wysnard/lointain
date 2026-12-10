//! The hero: the claim and a wide Air-styled mock Lointain window whose command bar opens, types
//! and picks a result on rune-motion springs—and accepts real typing (⌘T or click) in the live
//! Rune canvas. The results come from the browser's own ranker (`lointain_core::commands::rank`)
//! over a demo session with two real spaces (Personal and Work), each with its own Arc-style
//! pinned tiles and open tabs. Under reduced motion, and in the static export, it rests open on
//! its first query.

use lointain_core::Browser;
use lointain_core::commands::{HistoryEntry, Item, Kind, Sources, Target, rank};
use rune::{Cursor, Cx, El, Span, TextStyle, Tx, col, el, rich, row, spacer, text};
use rune_motion::{Animated, Spring};

use crate::State;
use crate::look::{Bp, Look, MEASURE};
use crate::script::{self, Beat};
use crate::ui::{Button, button, tag};

/// Result rows the bar shows at most.
const ROWS: usize = 5;

/// A demo session: Lointain's first run with Personal and Work spaces, each holding its own
/// Arc-style pinned tiles and regular tabs, plus browsing history.
pub struct Demo {
    pub browser: Browser,
    pub history: Vec<HistoryEntry>,
}

impl Demo {
    pub fn new() -> Demo {
        let mut browser = Browser::first_run(&["Personal".into(), "Work".into()]);
        let personal = browser.spaces[0].id;
        let work = browser.spaces[1].id;

        for (url, title) in [
            ("https://github.com/anomalyco/rune", "Rune"),
            ("https://news.ycombinator.com/", "Hacker News"),
            ("https://docs.rs/", "Docs.rs"),
        ] {
            if let Ok(id) = browser.new_tab(personal, url) {
                if let Some(tab) = browser.tab_mut(id) {
                    tab.title = title.into();
                }
                let _ = browser.pin(id);
            }
        }
        for (url, title) in [
            ("https://www.gnu.org/", "GNU Project"),
            ("https://www.rust-lang.org/", "Rust"),
            ("https://lointain.app/", "Lointain"),
        ] {
            if let Ok(id) = browser.new_tab(personal, url) {
                if let Some(tab) = browser.tab_mut(id) {
                    tab.title = title.into();
                }
            }
        }
        // Select GNU Project as Personal's active tab.
        if let Some(&first) = browser.spaces[0].tabs.first() {
            let _ = browser.select_tab(first);
        }

        // Work space has its own pins and tabs, matching how Lointain keeps spaces distinct.
        for (url, title) in [
            ("https://figma.com/", "Figma"),
            ("https://linear.app/", "Linear"),
            ("https://github.com/Wysnard/lointain", "GitHub"),
        ] {
            if let Ok(id) = browser.new_tab(work, url) {
                if let Some(tab) = browser.tab_mut(id) {
                    tab.title = title.into();
                }
                let _ = browser.pin(id);
            }
        }
        for (url, title) in [
            ("https://lointain.app/air", "Air Redesign"),
            ("https://lointain.app/perf", "Perf Budgets"),
            ("https://lointain.app/notes", "Release Notes"),
        ] {
            if let Ok(id) = browser.new_tab(work, url) {
                if let Some(tab) = browser.tab_mut(id) {
                    tab.title = title.into();
                }
            }
        }
        if let Some(&first_work) = browser.spaces[1].tabs.first() {
            let _ = browser.select_tab(first_work);
        }
        // Start in Personal.
        let _ = browser.switch_space(personal);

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

/// The bar's springs, script state, and interactive typing override.
pub struct Bar {
    pub beat: Beat,
    open: Animated<f32>,
    sel: Animated<f32>,
    /// When the script started, on the frame clock; `None` until the first poll after it plays.
    start: Option<f64>,
    pub playing: bool,
    /// True after the visitor clicks the bar or presses ⌘T/⌘L to type their own query.
    pub interactive: bool,
    pub typed_query: String,
    pub manual_sel: usize,
    /// What the page card and active tab show: the last real page opened.
    pub page: String,
    /// The host shown in the address pill and page card header, kept in sync with `page`.
    pub host: String,
    /// The frame clock's last reading.
    pub now: f64,
}

impl Default for Bar {
    fn default() -> Bar {
        Bar {
            beat: Beat::rest(),
            open: Animated::new(1.0),
            sel: Animated::new(0.0),
            start: None,
            playing: false,
            interactive: false,
            typed_query: String::new(),
            manual_sel: 0,
            page: "GNU Project".into(),
            host: "gnu.org".into(),
            now: 0.0,
        }
    }
}

/// The display host for a ranked page result (tab, history, direct URL, or search).
fn host_of(item: &Item, browser: &Browser) -> String {
    match &item.target {
        Target::Tab(id) => browser
            .tab(*id)
            .and_then(|t| lointain_core::url::host(&t.url))
            .unwrap_or_else(|| item.subtitle.clone()),
        Target::Open(u) => lointain_core::url::host(u).unwrap_or_else(|| item.subtitle.clone()),
        _ => item.subtitle.clone(),
    }
}

impl Bar {
    fn open_spring(look: &Look) -> Spring {
        // The theme's own bar timing, with a touch of bounce.
        Spring::new(look.t.motion.bar.max(0.05), 0.12)
    }

    pub fn active_query(&self) -> String {
        if self.interactive { self.typed_query.clone() } else { self.beat.text() }
    }

    pub fn active_sel(&self) -> usize {
        if self.interactive { self.manual_sel } else { self.beat.sel }
    }

    /// Visitor clicked the bar or pressed ⌘T: pause the script and accept live keystrokes.
    pub fn enter_interactive(&mut self) {
        self.interactive = true;
        self.playing = false;
        self.typed_query.clear();
        self.manual_sel = 0;
        self.open.set(1.0);
        self.sel.set(0.0);
    }

    pub fn leave_interactive(&mut self, resume_autoplay: bool) {
        self.interactive = false;
        self.typed_query.clear();
        self.manual_sel = 0;
        if resume_autoplay {
            self.playing = true;
            self.start = None;
        } else {
            self.stop();
        }
    }

    pub fn push_char(&mut self, ch: char) {
        if self.typed_query.chars().count() < 36 {
            self.typed_query.push(ch);
            self.manual_sel = 0;
            self.sel.set(0.0);
        }
    }

    pub fn pop_char(&mut self) {
        self.typed_query.pop();
        self.manual_sel = 0;
        self.sel.set(0.0);
    }

    pub fn move_sel(&mut self, next: usize) {
        self.manual_sel = next;
        self.sel.set(next as f32);
    }

    /// Applies a chosen ranked item; returns `Some(space_idx)` when the choice switches space.
    pub fn apply_choice(&mut self, item: &Item, demo: &Demo) -> Option<usize> {
        match (&item.kind, &item.target) {
            (Kind::Tab | Kind::History | Kind::Open | Kind::Search, _) => {
                self.page = item.title.clone();
                self.host = host_of(item, &demo.browser);
                None
            }
            (Kind::Space, Target::Space(id)) => {
                demo.browser.spaces.iter().position(|sp| sp.id == *id)
            }
            _ => None,
        }
    }

    /// The hero came into view or left it. Plays only when motion is allowed.
    pub fn visible(&mut self, on: bool, reduced: bool) {
        if self.interactive {
            return;
        }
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

    /// Steps the script to `t`. Returns (changed, moving, next wake in seconds, switch_space).
    pub fn tick(&mut self, t: f64, demo: &Demo, look: &Look) -> (bool, bool, Option<f64>, Option<usize>) {
        self.now = t;
        if !self.playing || self.interactive {
            return (false, false, None, None);
        }
        let start = *self.start.get_or_insert(t);
        let local = t - start;
        let beat = script::beat(local);
        let mut changed = false;
        let mut switch_space = None;
        if beat != self.beat {
            if beat.open != self.beat.open {
                self.open.animate_to(if beat.open { 1.0 } else { 0.0 }, Bar::open_spring(look), t);
            }
            if beat.sel != self.beat.sel {
                self.sel.animate_to(beat.sel as f32, Spring::new(0.22, 0.0), t);
            }
            if beat.chosen && !self.beat.chosen {
                if let Some(item) = demo.rank(&beat.text()).get(beat.sel) {
                    switch_space = self.apply_choice(item, demo);
                }
            }
            self.beat = beat;
            changed = true;
        }
        let moving = !self.open.is_settled(t) || !self.sel.is_settled(t);
        let wait = if moving { 0.0 } else { (script::next_change(local) - local).max(0.0) };
        (changed || moving, moving, Some(wait), switch_space)
    }

    fn open_now(&self) -> f32 {
        if self.interactive { 1.0 } else { self.open.sample(self.now).clamp(0.0, 1.2) }
    }
    fn sel_now(&self) -> f32 {
        if self.interactive { self.manual_sel as f32 } else { self.sel.sample(self.now) }
    }
}

/// Shared Air desktop wallpaper layer used behind both the hero demo window frame and Feature 03's
/// four transparency tiles so transparency reads identically everywhere.
pub fn wallpaper(look: &Look, key: &str, compact: bool) -> El {
    let (a, b, c) = if compact {
        ((52.0, -10.0, -14.0), (44.0, 26.0, 18.0), (36.0, 56.0, -8.0))
    } else {
        ((420.0, -90.0, -120.0), (380.0, 160.0, 180.0), (320.0, 520.0, -60.0))
    };
    el().key(key.to_owned()).w_full().h_full().fill(look.space(3).alpha(0.65)).a11y_hidden()
        .child(el().size(a.0, a.0).radius(a.0 / 2.0).fill(look.space(4).alpha(0.85)).absolute(a.1, a.2))
        .child(el().size(b.0, b.0).radius(b.0 / 2.0).fill(look.space(2).alpha(0.85)).absolute(b.1, b.2))
        .child(el().size(c.0, c.0).radius(c.0 / 2.0).fill(look.space(1).alpha(0.75)).absolute(c.1, c.2))
}

/// `title` with the ranker's hit letters in ink and the rest muted, truncated cleanly on narrow rows.
fn hit_text(item: &Item, look: &Look) -> El {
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
    rich(item.title.clone(), spans).font(look.ui_medium()).color(look.muted).truncate().grow(1.0).min_w(0.0)
}

fn kind_mark(item: &Item, look: &Look, i: usize) -> El {
    let glyph = match item.kind {
        Kind::Tab => "→",
        Kind::Open | Kind::Search => "↗",
        Kind::History => "↺",
        Kind::Command => "⌘",
        Kind::Space => "●",
    };
    el().key(format!("mark-{i}")).size(22.0, 22.0).radius(6.0).fill(look.wash(0.05)).center()
        .child(text(glyph).font(TextStyle::new(12.0, 500.0)).color(look.ink.alpha(0.75)))
}

/// The Air command bar floating over the page: fits its result count cleanly (no blank trailing
/// band) and accepts clicks or ⌘T typing in the live canvas.
fn bar(s: &State, look: &Look, bp: Bp, width: f32) -> El {
    let b = &s.bar;
    let query = b.active_query();
    let items = s.demo.rank(&query);
    let row_h = if bp.phone() { 30.0 } else { look.t.layout.row_height };
    let input_h = if bp.phone() { 40.0 } else { 46.0 };
    let foot_h = if bp.phone() { 26.0 } else { 30.0 };
    let row_gap = if bp.narrow() { 6.0 } else { 10.0 };
    let sub_max = if bp.narrow() { 74.0 } else { 180.0 };
    let open = b.open_now();
    let input = row().key("bar-input").w_full().h(input_h).px(14.0).gap(10.0).center_y()
        .cursor(Cursor::Text)
        .on_press(|s: &mut State| s.bar.enter_interactive())
        .child(text("›").font(TextStyle::new(16.0, 500.0)).color(look.ink))
        .child(if query.is_empty() {
            text("Type to search tabs, history or commands").key("bar-text").font(look.ui()).color(look.muted).truncate().grow(1.0).min_w(0.0)
        } else {
            text(query.clone()).key("bar-text").font(look.ui_medium()).color(look.ink)
        })
        .child(el().key("caret").size(1.5, 17.0).fill(look.accent).ml(-8.0))
        .child(spacer())
        .child(row().key("bar-hint").h(22.0).px(6.0).center_y().radius(5.0).border(1.0, look.line)
            .child(text("⌘T").font(TextStyle::new(12.0, 500.0)).color(look.muted)));
    let mut rows = col().key("bar-rows").w_full().py(6.0);
    let sel_y = 6.0 + b.sel_now().min(items.len().saturating_sub(1) as f32) * row_h;
    rows = rows.child(
        el().key("bar-sel").w((width - 12.0).max(0.0)).h(row_h).radius(look.t.radius.control)
            .fill(if !b.interactive && b.beat.chosen { look.wash(0.11) } else { look.wash(0.055) })
            .absolute(6.0, sel_y)
            .opacity(if items.is_empty() { 0.0 } else { 1.0 }),
    );
    for i in 0..ROWS {
        rows = rows.child(match items.get(i).cloned() {
            Some(item) => {
                let pick = item.clone();
                row().key(format!("row-{i}")).w_full().h(row_h).px(if bp.narrow() { 10.0 } else { 12.0 }).gap(row_gap).center_y()
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| {
                        s.apply_bar_choice(&pick);
                        if s.bar.interactive {
                            s.bar.leave_interactive(s.autoplay);
                        }
                    })
                    .child(kind_mark(&item, look, i))
                    .child(hit_text(&item, look))
                    .child(text(item.subtitle.clone()).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate().min_w(0.0).max_w(sub_max))
            }
            // Collapse unused slots to 0px height so short lists leave no blank band while
            // keeping the exact same element tree across states.
            None => row().key(format!("row-{i}")).w_full().h(0.0).clip_rounded(0.0),
        });
    }
    let foot_hint = if b.interactive {
        if bp.narrow() { "esc resume" } else { "type to filter · esc resume" }
    } else if bp.narrow() {
        "⌘T to type"
    } else {
        "click or ⌘T to type"
    };
    let foot = row().key("bar-foot").w_full().h(foot_h).px(if bp.narrow() { 10.0 } else { 14.0 }).gap(if bp.narrow() { 8.0 } else { 12.0 }).center_y().fill(look.wash(0.025))
        .child(text("↑↓ move").font(TextStyle::new(12.0, 400.0)).color(look.muted))
        .child(text("↵ open").font(TextStyle::new(12.0, 400.0)).color(look.muted))
        .child(spacer())
        .child(text(foot_hint).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate().min_w(0.0));
    col().key("bar").w(width).fill(look.surface).radius(look.t.radius.bar).clip_rounded(look.t.radius.bar)
        .border(look.t.borders.bar.width, look.bar_edge)
        .shadow(look.t.shadows.bar.y * open.min(1.0), look.t.shadows.bar.blur, look.bar_shadow)
        .opacity(open.min(1.0))
        .scale(0.97 + 0.03 * open)
        .offset(0.0, -10.0 * (1.0 - open))
        .instant_changes()
        .child(input)
        .child(el().key("bar-line").w_full().h(1.0).fill(look.line))
        .child(rows)
        .child(foot)
}

/// A minimal geometric site mark drawn in Air tokens (no generic capital-letter squares).
/// Every variant emits the exact same three-primitive tree so switching spaces never churns nodes.
fn site_mark(variant: usize, tint: rune::Color, look: &Look, box_size: f32) -> El {
    let fg = look.ink.alpha(0.74);
    let (a, b, c) = match variant % 6 {
        // Split window mark (Rune / Figma).
        0 => (
            el().size(3.0, 9.0).radius(1.0).fill(fg.alpha(0.48)).absolute(0.0, 0.5),
            el().size(5.5, 9.0).radius(1.5).fill(fg).absolute(4.5, 0.5),
            el().size(2.0, 2.0).radius(1.0).fill(look.page.alpha(0.85)).absolute(6.2, 2.2),
        ),
        // Three stacked bars (Hacker News / Linear).
        1 => (
            el().size(10.0, 2.0).radius(1.0).fill(fg).absolute(0.0, 1.0),
            el().size(7.0, 2.0).radius(1.0).fill(fg.alpha(0.68)).absolute(0.0, 4.2),
            el().size(9.0, 2.0).radius(1.0).fill(fg.alpha(0.45)).absolute(0.0, 7.4),
        ),
        // Document sheet mark (Docs.rs / GitHub).
        2 => (
            el().size(9.0, 10.0).radius(2.0).border(1.25, fg).absolute(0.5, 0.0),
            el().size(4.5, 1.4).radius(0.7).fill(fg).absolute(2.7, 3.0),
            el().size(3.2, 1.4).radius(0.7).fill(fg.alpha(0.6)).absolute(2.7, 5.8),
        ),
        // Concentric ring (GNU / Air Redesign).
        3 => (
            el().size(10.0, 10.0).radius(5.0).border(1.5, fg).absolute(0.0, 0.0),
            el().size(3.6, 3.6).radius(1.8).fill(fg).absolute(3.2, 3.2),
            el().size(0.0, 0.0).absolute(0.0, 0.0),
        ),
        // Bento grid (Rust / Perf Budgets).
        4 => (
            el().size(4.2, 4.2).radius(1.2).fill(fg).absolute(0.4, 0.4),
            el().size(4.2, 4.2).radius(1.2).fill(fg.alpha(0.45)).absolute(5.4, 0.4),
            el().size(9.2, 4.0).radius(1.2).fill(fg.alpha(0.72)).absolute(0.4, 5.6),
        ),
        // Command pill (Lointain / Release Notes).
        _ => (
            el().size(10.0, 6.6).radius(3.3).border(1.4, fg).absolute(0.0, 1.7),
            el().size(2.4, 2.4).radius(1.2).fill(fg).absolute(2.2, 3.8),
            el().size(2.8, 1.4).radius(0.7).fill(fg.alpha(0.6)).absolute(5.4, 4.3),
        ),
    };
    row().size(box_size, box_size).radius((box_size * 0.28).round()).fill(tint.alpha(0.24)).center()
        .child(el().size(10.0, 10.0).child(a).child(b).child(c))
}

/// An Arc-style pinned tile in the sidebar grid.
fn pin_tile(key: String, variant: usize, tint: rune::Color, look: &Look, bp: Bp) -> El {
    let h = if bp.phone() { 34.0 } else { 38.0 };
    row().key(key).w(0.0).grow(1.0).h(h).radius(look.t.radius.control + 1.0)
        .fill(look.wash(0.06)).center()
        .child(site_mark(variant, tint, look, 22.0))
}

/// A sidebar tab row: the selected tab is a crisp white pill with a soft shadow.
fn tab_row(key: String, title: &str, variant: usize, active: bool, tint: rune::Color, look: &Look, bp: Bp) -> El {
    let px = if bp.phone() { 6.0 } else { 8.0 };
    let gap = if bp.phone() { 6.0 } else { 8.0 };
    let row_h = if bp.phone() { 30.0 } else { look.t.layout.row_height - 2.0 };
    let r = row().key(key).w_full().h(row_h).px(px).gap(gap).center_y()
        .radius(look.t.radius.control)
        .child(site_mark(variant, tint, look, 18.0))
        .child(text(title.to_owned())
            .font(if active { look.ui_medium() } else { look.ui() })
            .color(if active { look.ink } else { look.ink.alpha(0.68) })
            .truncate().grow(1.0).min_w(0.0));
    if active {
        r.fill(look.surface)
            .border(1.0, look.wash(0.05))
            .shadow(look.t.shadows.active_tab.y, look.t.shadows.active_tab.blur, look.tab_shadow)
    } else {
        r
    }
}

/// Real Air-quiet editorial copy for each page the demo shows, replacing grey skeleton bars.
struct PageContent {
    nav: [&'static str; 3],
    summary: &'static str,
    left_tag: &'static str,
    left_title: &'static str,
    left_sub: &'static str,
    right_top_title: &'static str,
    right_top_sub: &'static str,
    right_bot_title: &'static str,
    right_bot_sub: &'static str,
}

fn page_content(title: &str) -> PageContent {
    match title {
        "Zoom Earth" => PageContent {
            nav: ["Satellite", "Radar", "Wind"],
            summary: "Live weather satellite map updated every ten minutes.",
            left_tag: "LIVE SATELLITE",
            left_title: "Paris · 48.85° N, 2.35° E",
            left_sub: "Clear sky · 12 km/h WNW",
            right_top_title: "Precipitation",
            right_top_sub: "Dry next 6 h",
            right_bot_title: "Cloud cover",
            right_bot_sub: "14% high cirrus",
        },
        "Air Redesign" => PageContent {
            nav: ["Tokens", "Spaces", "Glass"],
            summary: "One light look for Lointain: pastel frames and solid white pages.",
            left_tag: "AIR SPEC",
            left_title: "Per-space pastel frame",
            left_sub: "6 palette swatches or any #hex",
            right_top_title: "Transparency",
            right_top_sub: "None, low, medium, high",
            right_bot_title: "Page surface",
            right_bot_sub: "Always solid white",
        },
        "Rust" => PageContent {
            nav: ["Install", "Learn", "Crates"],
            summary: "A language for reliable and efficient systems software.",
            left_tag: "TOOLCHAIN",
            left_title: "Cargo & rustc",
            left_sub: "Zero-cost abstractions",
            right_top_title: "Docs.rs",
            right_top_sub: "Crate reference",
            right_bot_title: "Clippy",
            right_bot_sub: "Built-in lints",
        },
        _ => PageContent {
            nav: ["About", "Philosophy", "Software"],
            summary: "The GNU operating system — free software developed since 1983.",
            left_tag: "FREE SOFTWARE",
            left_title: "Four essential freedoms",
            left_sub: "Run, study, share and improve.",
            right_top_title: "GNU Emacs",
            right_top_sub: "Extensible editor",
            right_bot_title: "Documentation",
            right_bot_sub: "Manuals & guides",
        },
    }
}

/// The mock Lointain window in Air: pastel space frame with live transparency over the shared Air
/// desktop wallpaper, Arc-style pinned tiles, white-pill active tab, real spaces from
/// `Demo::browser`, real editorial white page card and the typeable Air command bar over it.
fn window(s: &State, cx: &Cx<State>, look: &Look, bp: Bp) -> El {
    let w = cx.layout_size("window").map_or(1036.0, |[w, _]| w);
    let h = if bp.phone() { 434.0 } else { 456.0 };
    let side_w = if bp.narrow() { 122.0 } else if bp.phone() { 132.0 } else { 224.0 };
    let gutter = look.t.layout.gutter;
    let b = &s.demo.browser;
    let active_space = &b.spaces[s.active_space.min(b.spaces.len().saturating_sub(1))];
    let space_tint = look.space(s.space_idx);
    let frame_bg = s.frame_fill();

    // Top window chrome inside sidebar: traffic lights + subtle nav glyphs.
    let lights = row().key("lights").w_full().h(if bp.phone() { 20.0 } else { 26.0 }).px(6.0).center_y().gap(6.0)
        .child(el().size(9.5, 9.5).radius(4.75).fill(look.wash(0.16)))
        .child(el().size(9.5, 9.5).radius(4.75).fill(look.wash(0.16)))
        .child(el().size(9.5, 9.5).radius(4.75).fill(look.wash(0.16)))
        .child(spacer())
        .child(text("‹").font(TextStyle::new(14.0, 400.0)).color(look.ink.alpha(0.45)))
        .child(text("›").font(TextStyle::new(14.0, 400.0)).color(look.ink.alpha(0.25)));

    // Address pill driven by the active page's host.
    let addr = row().key("address").w_full().h(if bp.phone() { 26.0 } else { 30.0 }).px(10.0).gap(6.0).center_y()
        .radius(look.t.radius.control).fill(look.wash(0.055))
        .child(text(s.bar.host.clone()).font(TextStyle::new(12.0, 400.0)).color(look.ink.alpha(0.75)).truncate().grow(1.0).min_w(0.0));

    // Space title row backed by the demo browser's real spaces ("Personal" / "Work").
    let space_head = row().key("space-name").w_full().h(18.0).px(6.0).gap(6.0).center_y()
        .child(el().size(7.0, 7.0).radius(3.5).fill(space_tint))
        .child(text(active_space.name.to_uppercase()).font(TextStyle::new(12.0, 500.0).tracking(0.4)).color(look.ink.alpha(0.68)).truncate().grow(1.0).min_w(0.0));

    // Arc-style pinned tiles from the active space's real pinned tabs.
    let mut pins = row().key("pins").w_full().gap(5.0);
    for (i, _id) in active_space.pinned.iter().take(3).enumerate() {
        let variant = (i + s.active_space * 3) % 6;
        pins = pins.child(pin_tile(format!("pin-{i}"), variant, look.space((i + s.active_space) % 6), look, bp));
    }

    // Active tab as a crisp white pill, followed by the active space's remaining tabs.
    let chosen = s.bar.page.clone();
    let mut tabs = col().key("tabs").w_full().gap(2.0)
        .max_h(if bp.phone() { 32.0 } else { 220.0 })
        .clip_rounded(0.0)
        .child(tab_row("tab-page".into(), &chosen, 3 + s.active_space, true, space_tint, look, bp));
    for (i, &id) in active_space.tabs.iter().skip(1).enumerate() {
        if let Some(tab) = b.tab(id) {
            tabs = tabs.child(tab_row(format!("tab-{i}"), &tab.title, 4 + i, false, look.space(i + 2), look, bp));
        }
    }

    // Bottom spaces strip: real spaces in Demo::browser (Personal and Work), keyboard focusable
    // with generous hit areas, plus a subtle "+".
    let mut spaces = row().key("spaces").role("group").label("Browser spaces").w_full().h(34.0).px(2.0).gap(2.0).center_y();
    for (i, sp) in b.spaces.iter().enumerate() {
        let active = i == s.active_space;
        let c = if active { space_tint } else { look.space(i) };
        let dot = if active {
            el().size(10.0, 10.0).radius(5.0).fill(c).border(1.0, look.ink.alpha(0.32))
        } else {
            el().size(8.5, 8.5).radius(4.25).border(1.5, c.alpha(0.85))
        };
        spaces = spaces.child(
            row().key(format!("space-dot-{i}")).role("button").label(format!("Space {}", sp.name))
                .size(34.0, 34.0).radius(17.0).center()
                .cursor(Cursor::Pointer).hover(look.wash(0.06))
                .on_press(move |s: &mut State| s.select_browser_space(i))
                .child(dot),
        );
    }
    spaces = spaces.child(text("+").font(TextStyle::new(13.0, 400.0)).color(look.muted).ml(2.0).a11y_hidden());

    let sidebar = col().key("side").w(side_w).min_w(side_w).clip_soft(0.0).h_full()
        .pt(4.0).pb(2.0).px(if bp.phone() { 4.0 } else { 6.0 }).gap(if bp.phone() { 5.0 } else { 8.0 })
        .child(lights.a11y_hidden())
        .child(addr.a11y_hidden())
        .child(space_head.a11y_hidden())
        .child(pins.a11y_hidden())
        .child(el().key("side-line").w_full().h(1.0).fill(look.wash(0.08)).a11y_hidden())
        .child(tabs.a11y_hidden())
        .child(spacer())
        .child(spaces);

    // Pure white page card inside the pastel Air frame: real editorial content for the active page.
    let pc = page_content(&chosen);
    let left_card = col().w(if bp.phone() { 0.0 } else { 0.0 }).w_full().min_w(0.0).grow(if bp.phone() { 1.0 } else { 1.25 }).h_full()
        .padding(if bp.phone() { 10.0 } else { 14.0 }).gap(if bp.phone() { 4.0 } else { 6.0 })
        .radius(look.t.radius.control + 2.0).clip_rounded(look.t.radius.control + 2.0).fill(look.card)
        .child(text(pc.left_tag).font(TextStyle::new(12.0, 500.0)).color(look.muted).wrap())
        .child(text(pc.left_title).font(TextStyle::new(if bp.phone() { 13.0 } else { 13.5 }, 500.0)).color(look.ink).wrap())
        .child(text(pc.left_sub).font(TextStyle::new(12.0, 400.0)).color(look.muted).wrap())
        .child(spacer())
        .child(row().w_full().h(48.0).radius(6.0).fill(space_tint.alpha(0.18)).px(10.0).center_y()
            .child(el().size(8.0, 8.0).radius(4.0).fill(space_tint))
            .child(el().ml(8.0).grow(1.0).max_w(90.0).h(5.0).radius(2.5).fill(look.wash(0.12))));
    let right_cards = col().w(0.0).min_w(0.0).grow(if bp.phone() { 0.0 } else { 1.0 })
        .h(if bp.phone() { 0.0 } else { 0.0 })
        .max_w(if bp.phone() { 0.0 } else { 400.0 })
        .max_h(if bp.phone() { 0.0 } else { 400.0 })
        .clip_rounded(0.0)
        .gap(10.0)
        .child(col().w_full().min_w(0.0).grow(1.0).padding(12.0).gap(3.0)
            .radius(look.t.radius.control + 2.0).clip_rounded(look.t.radius.control + 2.0).fill(look.card)
            .child(text(pc.right_top_title).font(TextStyle::new(12.5, 500.0)).color(look.ink).truncate())
            .child(text(pc.right_top_sub).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate()))
        .child(col().w_full().min_w(0.0).grow(1.0).padding(12.0).gap(3.0)
            .radius(look.t.radius.control + 2.0).clip_rounded(look.t.radius.control + 2.0).fill(look.card)
            .child(text(pc.right_bot_title).font(TextStyle::new(12.5, 500.0)).color(look.ink).truncate())
            .child(text(pc.right_bot_sub).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate()));
    let card_grid = if bp.phone() {
        col().key("card-media").w_full().min_w(0.0).grow(1.0).mt(6.0).gap(0.0)
            .child(left_card)
            .child(right_cards)
    } else {
        row().key("card-media").w_full().min_w(0.0).grow(1.0).mt(8.0).gap(10.0)
            .child(left_card.w(0.0))
            .child(right_cards.h_full())
    };
    let page_nav = row().key("card-nav").gap(10.0).center_y()
        .max_w(if bp.phone() { 0.0 } else { 260.0 })
        .max_h(if bp.phone() { 0.0 } else { 24.0 })
        .clip_rounded(0.0)
        .child(text(pc.nav[0]).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate())
        .child(text(pc.nav[1]).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate())
        .child(text(pc.nav[2]).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate());

    let card = col().key("card").grow(1.0).min_w(0.0).h_full()
        .fill(look.page).radius(look.t.radius.page).clip_rounded(look.t.radius.page)
        .shadow(look.t.shadows.page.y, look.t.shadows.page.blur, look.page_shadow)
        .padding(if bp.phone() { 14.0 } else { 24.0 }).gap(6.0)
        .child(row().key("card-kicker").w_full().gap(10.0).center_y()
            .child(row().gap(6.0).center_y().min_w(0.0)
                .child(el().size(6.0, 6.0).radius(3.0).fill(space_tint))
                .child(text(s.bar.host.clone()).font(TextStyle::new(12.0, 500.0)).color(look.ink.alpha(0.75)).truncate()))
            .child(spacer())
            .child(page_nav))
        .child(text(chosen).key("card-title").font(TextStyle::new(if bp.phone() { 17.0 } else { 21.0 }, 500.0).lh(if bp.phone() { 22.0 } else { 26.0 }).tracking(-0.3)).color(look.ink).wrap().mt(2.0))
        .child(text(pc.summary).key("card-summary").font(TextStyle::new(12.5, 400.0).lh(18.0)).color(look.muted).wrap())
        .child(card_grid);

    // Center the command bar over the white page card on tablet/desktop, matching static and canvas.
    let (bar_w, bar_x, bar_y) = if bp.phone() {
        let bw = (w - 2.0 * gutter - 12.0).min(288.0).max(180.0);
        let bx = ((w - bw) / 2.0).max(gutter);
        (bw, bx, 168.0)
    } else {
        let card_x = gutter + side_w + gutter;
        let card_w = (w - card_x - gutter).max(240.0);
        let bw = (card_w - 48.0).min(460.0).max(240.0);
        let bx = card_x + ((card_w - bw) / 2.0).max(0.0);
        (bw, bx, 118.0)
    };

    let win_r = look.t.radius.page + gutter;
    el().key("window").w_full().h(h).radius(win_r).clip_rounded(win_r)
        .fill(look.card)
        .border(1.0, look.wash(0.08))
        .shadow(22.0, 60.0, look.wash(0.14))
        .role("region")
        .label("Interactive Lointain Air window demo")
        .child(wallpaper(look, "win-wall", false).absolute(0.0, 0.0))
        .child(
            row().key("window-frame").w_full().h_full().padding(gutter).gap(gutter)
                .fill(frame_bg)
                .child(sidebar)
                .child(card.a11y_hidden())
                .child(bar(s, look, bp, bar_w).absolute(bar_x, bar_y).a11y_hidden()),
        )
}

pub fn hero(s: &State, cx: &Cx<State>, look: &Look, bp: Bp) -> El {
    let reduced = cx.is_reduced_motion();
    let autoplay = s.autoplay;
    let title_col = col().key("hero-title").items_start().min_w(0.0)
        .child(tag("eyebrow", "Preview · macOS", look))
        .child(text("Type where you want to go.").key("hero-h").role("heading").level(1)
            .font(bp.h1()).color(look.ink).wrap().selectable(true)
            .max_w(if bp.phone() { 260.0 } else { 340.0 })
            .mt(if bp.phone() { 6.0 } else { 10.0 }));
    let copy_col = col().key("hero-copy").items_start().min_w(0.0)
        .child(text("Lointain is a minimal browser for macOS that you drive from one command bar, for people who would rather type than click. Real Chromium draws the page, so sites and extensions work as they do anywhere. Next: an AI agent, a ⌘T away in the same bar.")
            .key("lede").font(bp.lede()).color(look.muted).wrap().selectable(true).max_w(MEASURE))
        .child(row().key("actions").flex_wrap().gap(10.0).mt(if bp.phone() { 12.0 } else { 16.0 })
            .child(button("get", "Get the preview", "#download", Button::Primary, look))
            .child(button("tour", "See how it works", "#features", Button::Quiet, look)));
    let (title_col, copy_col, head) = if bp.phone() {
        (title_col.w_full(), copy_col.w_full(), col().gap(8.0))
    } else {
        (title_col.w(0.0).grow(0.92), copy_col.w(0.0).grow(1.08), row().gap(44.0).items_start())
    };
    let words = head.key("hero-text").w_full().child(title_col).child(copy_col);

    // Soft grey showcase stage card with a large soft shadow, framing the floating Air window.
    let stage = col().key("shown").w_full().min_w(0.0)
        .padding(if bp.phone() { 10.0 } else { 20.0 })
        .radius(if bp.phone() { 16.0 } else { 24.0 })
        .fill(look.card)
        .border(1.0, look.wash(0.05))
        .shadow(20.0, 64.0, look.wash(0.08))
        .on_visible(move |s: &mut State, on: bool, _tx: &mut Tx| s.bar.visible(on && autoplay, reduced))
        .child(window(s, cx, look, bp));

    col().key("hero").w_full()
        .pt(if bp.phone() { 8.0 } else { 14.0 })
        .pb(if bp.phone() { 44.0 } else { 68.0 })
        .gap(if bp.phone() { 14.0 } else { 20.0 })
        .child(words)
        .child(stage)
}
