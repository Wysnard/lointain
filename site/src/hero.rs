//! The hero: the claim and a wide Air-styled mock Lointain window whose command bar opens, types
//! and picks a result on rune-motion springs—and is a real focusable `rune::text_input` visitors
//! can click, Tab into, or press `/` to type in live. Results come from the browser's own ranker
//! (`lointain_core::commands::rank`) over a demo session with two real spaces (Personal and Work),
//! each with its own Arc-style pinned tiles and open tabs. Under reduced motion, and in the static
//! export, it rests open on its first query.

use lointain_core::Browser;
use lointain_core::commands::{HistoryEntry, Item, Kind, Sources, Target, rank};
use rune::{Cursor, Cx, El, Key, KeyEvent, Span, TextEdit, TextStyle, Tx, col, el, rich, row, spacer, text, text_input};
use rune_motion::{Animated, Spring};

use lointain_ui::bar as ui_bar;
use lointain_ui::sidebar::{self as ui_sidebar, RowFill, TitleInk};

use crate::State;
use crate::look::{Bp, Look, MEASURE};
use crate::script::{self, Beat};
use crate::ui::{Button, button, tag};

/// Key of the interactive command bar text field, used by `Tx::focus`.
pub const BAR_INPUT: &str = "bar-input";

/// Result rows the bar shows at most.
const ROWS: usize = 5;

/// Seconds the demo leaves a visitor's chosen page untouched before resuming autoplay.
const IDLE_RESUME_SECS: f64 = 8.5;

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
            now: 3,
            picks: &[],
            mods: &[],
            search_template: "https://duckduckgo.com/?q={}",
            search_name: "DuckDuckGo",
            preview_pdfs: true,
        };
        let mut items = rank(query, &src);
        items.truncate(ROWS);
        items
    }
}

/// The display host for a ranked page result (tab, history, direct URL, or search).
pub fn host_of(item: &Item, browser: &Browser) -> String {
    if item.kind == Kind::Search {
        return "duckduckgo.com".into();
    }
    match &item.target {
        Target::Tab(id) => browser
            .tab(*id)
            .and_then(|t| lointain_core::url::host(&t.url))
            .unwrap_or_else(|| item.subtitle.clone()),
        Target::Open(u) => lointain_core::url::host(u).unwrap_or_else(|| item.subtitle.clone()),
        _ => item.subtitle.clone(),
    }
}

/// The bar's springs, script state, real `TextEdit` model, and idle resume timer.
pub struct Bar {
    pub beat: Beat,
    pub query: TextEdit,
    open: Animated<f32>,
    sel: Animated<f32>,
    /// When the script started, on the frame clock; `None` until the first poll after it plays.
    start: Option<f64>,
    /// When autoplay may resume after the visitor picks a result or leaves the bar.
    pub resume_at: Option<f64>,
    pub playing: bool,
    /// True while the visitor is actively driving the bar.
    pub interactive: bool,
    pub manual_sel: usize,
    /// What the page card shows: the last real page opened.
    pub page: String,
    /// The host shown in the address pill and page card header, kept in sync with `page`.
    pub host: String,
    /// The frame clock's last reading.
    pub now: f64,
}

impl Default for Bar {
    fn default() -> Bar {
        let rest = Beat::rest();
        Bar {
            query: TextEdit::new(rest.text()),
            beat: rest,
            open: Animated::new(1.0),
            sel: Animated::new(0.0),
            start: None,
            resume_at: None,
            playing: false,
            interactive: false,
            manual_sel: 0,
            page: "GNU Project".into(),
            host: "gnu.org".into(),
            now: 0.0,
        }
    }
}

impl Bar {
    fn open_spring(look: &Look) -> Spring {
        // The theme's own bar timing, with a touch of bounce.
        Spring::new(look.t.motion.bar.max(0.05), 0.12)
    }

    pub fn active_query(&self) -> String {
        if self.interactive { self.query.text.clone() } else { self.beat.text() }
    }

    pub fn active_sel(&self) -> usize {
        if self.interactive { self.manual_sel } else { self.beat.sel }
    }

    /// Visitor focused the bar, clicked the address pill, or pressed `/`: pause the script,
    /// clear the demo query, and accept live keystrokes in the real `TextEdit`.
    pub fn enter_interactive(&mut self) {
        self.interactive = true;
        self.playing = false;
        self.resume_at = None;
        self.query = TextEdit::new("");
        self.query.focused = true;
        self.manual_sel = 0;
        self.open.set(1.0);
        self.sel.set(0.0);
    }

    /// Visitor picked a result or pressed Escape: close the bar cleanly and leave their chosen
    /// page on screen for `IDLE_RESUME_SECS` before autoplay resumes.
    pub fn after_choose(&mut self, resume_autoplay: bool, look: &Look) {
        self.interactive = false;
        self.playing = false;
        self.query.focused = false;
        self.manual_sel = 0;
        self.open.animate_to(0.0, Bar::open_spring(look), self.now);
        self.resume_at = if resume_autoplay { Some(self.now + IDLE_RESUME_SECS) } else { None };
    }

    /// Visitor tabbed or clicked away from the field without pressing Enter.
    pub fn leave_to_idle(&mut self, resume_autoplay: bool, delay: f64) {
        self.interactive = false;
        self.playing = false;
        self.query.focused = false;
        if resume_autoplay {
            self.resume_at = Some(self.now + delay);
        } else {
            self.stop();
        }
    }

    pub fn move_sel(&mut self, next: usize) {
        self.manual_sel = next;
        self.sel.set(next as f32);
    }

    /// The hero came into view or left it. Plays only when motion is allowed.
    pub fn visible(&mut self, on: bool, reduced: bool) {
        if self.interactive || self.resume_at.is_some() {
            if !on {
                self.resume_at = None;
                self.interactive = false;
                self.stop();
            }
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
        self.resume_at = None;
        self.beat = Beat::rest();
        self.query = TextEdit::new(self.beat.text());
        self.open.set(1.0);
        self.sel.set(0.0);
    }

    /// Steps the script to `t`. Returns (changed, moving, next wake in seconds, picked item).
    pub fn tick(&mut self, t: f64, demo: &Demo, look: &Look) -> (bool, bool, Option<f64>, Option<Item>) {
        self.now = t;
        if self.interactive {
            return (false, false, None, None);
        }
        if let Some(at) = self.resume_at {
            let moving = !self.open.is_settled(t) || !self.sel.is_settled(t);
            if t < at {
                let wait = if moving { 0.0 } else { (at - t).max(0.0) };
                return (moving, moving, Some(wait), None);
            }
            self.resume_at = None;
            self.playing = true;
            self.start = Some(t);
        }
        if !self.playing {
            let moving = !self.open.is_settled(t) || !self.sel.is_settled(t);
            if !moving {
                return (false, false, None, None);
            }
            return (true, true, Some(0.0), None);
        }
        let start = *self.start.get_or_insert(t);
        let local = t - start;
        let beat = script::beat(local);
        let mut changed = false;
        let mut picked = None;
        if beat != self.beat {
            if beat.open != self.beat.open {
                self.open.animate_to(if beat.open { 1.0 } else { 0.0 }, Bar::open_spring(look), t);
            }
            if beat.sel != self.beat.sel {
                self.sel.animate_to(beat.sel as f32, Spring::new(0.22, 0.0), t);
            }
            if beat.chosen && !self.beat.chosen {
                picked = demo.rank(&beat.text()).get(beat.sel).cloned();
            }
            self.query = TextEdit::new(beat.text());
            self.beat = beat;
            changed = true;
        }
        let moving = !self.open.is_settled(t) || !self.sel.is_settled(t);
        let wait = if moving { 0.0 } else { (script::next_change(local) - local).max(0.0) };
        (changed || moving, moving, Some(wait), picked)
    }

    fn open_now(&self) -> f32 {
        if self.interactive { 1.0 } else { self.open.sample(self.now).clamp(0.0, 1.2) }
    }
    fn sel_now(&self) -> f32 {
        if self.interactive { self.manual_sel as f32 } else { self.sel.sample(self.now) }
    }
}

/// Keys while the real `rune::text_input` inside the bar has focus: arrows move, Enter opens
/// and closes the bar cleanly (holding the visitor's choice), Escape closes. Printable typing,
/// Space (without scrolling the page), Backspace and editing are handled natively by `text_input`.
fn bar_field_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let query = s.bar.active_query();
    let items = s.demo.rank(&query);
    match ev.key {
        Key::Down => {
            if !items.is_empty() {
                s.bar.move_sel((s.bar.active_sel() + 1) % items.len());
            }
            tx.instant();
            true
        }
        Key::Up => {
            if !items.is_empty() {
                s.bar.move_sel((s.bar.active_sel() + items.len() - 1) % items.len());
            }
            tx.instant();
            true
        }
        Key::Enter => {
            if let Some(item) = items.get(s.bar.active_sel()).cloned() {
                s.apply_bar_choice(&item);
            }
            s.bar.after_choose(s.autoplay, &s.look);
            tx.blur();
            tx.instant();
            true
        }
        Key::Escape => {
            s.bar.after_choose(s.autoplay, &s.look);
            tx.blur();
            tx.instant();
            true
        }
        _ => false,
    }
}

/// The browser's result title (`ui_bar::title_font`), with the ranker's hit letters in ink and
/// the rest muted: the site's one addition, so a visitor sees why a row matched.
fn hit_text(item: &Item, ul: &lointain_ui::Look, selected: bool) -> El {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, (at, ch)) in item.title.char_indices().enumerate() {
        if item.hits.contains(&i) {
            match runs.last_mut() {
                Some(run) if run.1 == at => run.1 = at + ch.len_utf8(),
                _ => runs.push((at, at + ch.len_utf8())),
            }
        }
    }
    let spans = runs.into_iter().map(|(a, b)| Span::new(a, b).color(ul.ink)).collect();
    rich(item.title.clone(), spans).font(ui_bar::title_font(ul, selected)).color(ul.muted).truncate().min_w(0.0).shrink_by(1.0)
}

/// The row's kind as a text glyph in the browser's icon ink: the site draws no SVG icons (Rune's
/// `svg` feature would weigh on the wasm), so it stands in for `lointain_ui::icons::for_kind`.
fn kind_mark(item: &Item, ul: &lointain_ui::Look, i: usize) -> El {
    let glyph = match item.kind {
        Kind::Tab => "→",
        Kind::Open | Kind::Search => "↗",
        Kind::History => "↺",
        Kind::Command => "⌘",
        Kind::Space => "●",
        // The demo has no tab of its own to act on.
        Kind::Here => "",
    };
    ui_bar::result_lead(text(glyph).font(ul.font(13.0, 500.0)).color(ui_bar::icon_ink(ul))).key(format!("mark-{i}"))
}

/// The Air command bar floating over the page: backed by a real focusable `rune::text_input` so
/// clicking, Tabbing, or pressing `/` focuses and types live (with Space never scrolling the page),
/// while fitting its result count tightly.
fn bar(s: &State, look: &Look, ul: &lointain_ui::Look, bp: Bp, width: f32) -> El {
    let b = &s.bar;
    let query = b.active_query();
    let items = s.demo.rank(&query);
    let row_h = if bp.phone() { 28.0 } else { ui_bar::RESULT_ROW };
    let input_h = if bp.phone() { 38.0 } else { 44.0 };
    let foot_h = if bp.phone() { 26.0 } else { 28.0 };
    let open = b.open_now();

    // Live WebGPU canvas mounts the real focusable `rune::text_input`; the native static `--html`
    // export (where `autoplay == false` and no JS runs yet) renders the resting query + caret as
    // plain text so non-WebGPU browsers and first paint show "zoom|" cleanly.
    let field = if s.autoplay || b.interactive {
        text_input(&b.query, look.ui_medium())
            .key(BAR_INPUT)
            .label("Try the command bar")
            .placeholder("Search tabs, history, commands", look.muted)
            .color(look.ink)
            .caret(look.accent, look.accent.alpha(0.25))
            .grow(1.0)
            .min_w(0.0)
            .h(input_h - 6.0)
            .align_y(rune::Align::Center)
            .on_edit(|s: &mut State| &mut s.bar.query)
            .on_focus_change(|s: &mut State, focused: bool, tx: &mut Tx| {
                if focused {
                    if !s.bar.interactive {
                        s.bar.enter_interactive();
                    }
                    tx.instant();
                } else if s.bar.interactive {
                    s.bar.leave_to_idle(s.autoplay, IDLE_RESUME_SECS);
                }
            })
            .on_input_change(|s: &mut State, tx: &mut Tx| {
                if !s.bar.interactive {
                    s.bar.interactive = true;
                    s.bar.playing = false;
                    s.bar.resume_at = None;
                    s.bar.open.set(1.0);
                }
                s.bar.manual_sel = 0;
                s.bar.sel.set(0.0);
                tx.instant();
            })
            .on_input_key(bar_field_key)
    } else {
        row().key(BAR_INPUT).grow(1.0).min_w(0.0).h(input_h - 6.0).center_y()
            .child(text(query.clone()).font(look.ui_medium()).color(look.ink))
            .child(el().size(1.5, 16.0).fill(look.accent).ml(1.0))
    };

    let input = row().key("bar-input-row").w_full().h(input_h).px(14.0).gap(10.0).center_y()
        .cursor(Cursor::Text)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            if !s.bar.interactive {
                s.bar.enter_interactive();
            }
            tx.focus(BAR_INPUT, false);
            tx.instant();
        })
        .child(text("›").font(TextStyle::new(16.0, 500.0)).color(look.ink).a11y_hidden())
        .child(field)
        .child(ui_bar::key_cap(ul, "⌘T").key("bar-hint").a11y_hidden());

    let mut rows = col().key("bar-rows").w_full().py(5.0).a11y_hidden();
    let sel_y = 5.0 + b.sel_now().min(items.len().saturating_sub(1) as f32) * row_h;
    // The browser's selected-row wash and leading marker, sliding between rows on a spring.
    rows = rows.child(
        el().key("bar-sel").w((width - 12.0).max(0.0)).h(row_h).radius(ui_bar::row_radius(look.t.radius.bar))
            .fill(if !b.interactive && b.beat.chosen { ul.wash(0.11) } else { ui_bar::selected_wash(ul) })
            .absolute(6.0, sel_y)
            .opacity(if items.is_empty() { 0.0 } else { 1.0 })
            .child(ui_bar::marker(ul, ul.accent, row_h)),
    );
    let selected = b.sel_now().round() as usize;
    for i in 0..ROWS {
        rows = rows.child(match items.get(i).cloned() {
            Some(item) => {
                let pick = item.clone();
                let mut r = ui_bar::result_row(look.t.radius.bar).key(format!("row-{i}")).h(row_h);
                if bp.narrow() {
                    r = r.px(10.0).gap(6.0);
                }
                r.cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        s.apply_bar_choice(&pick);
                        s.bar.after_choose(s.autoplay, &s.look);
                        tx.blur();
                        tx.instant();
                    })
                    .child(kind_mark(&item, ul, i))
                    .child(ui_bar::result_words(ul, hit_text(&item, ul, i == selected), &item.subtitle, i == selected))
            }
            None => row().key(format!("row-{i}")).w_full().h(0.0).clip_rounded(0.0),
        });
    }

    // Never instruct browser visitors to press ⌘T (reserved by their browser), and show no
    // typing hint on the static export where the live canvas is absent.
    let foot_hint = if b.interactive {
        if bp.narrow() { "esc close" } else { "type to filter · esc close" }
    } else if s.autoplay {
        if bp.narrow() { "tap to type" } else { "click or / to type" }
    } else {
        ""
    };
    let foot = row().key("bar-foot").w_full().h(foot_h).px(if bp.narrow() { 10.0 } else { 14.0 }).gap(if bp.narrow() { 8.0 } else { 12.0 }).center_y().fill(look.wash(0.025)).a11y_hidden()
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
        .child(el().key("bar-line").w_full().h(1.0).fill(look.line).a11y_hidden())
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

/// An Arc-style pinned tile in the sidebar grid; lifts to crisp white when selected.
fn pin_tile(key: String, id: lointain_core::TabId, variant: usize, active: bool, tint: rune::Color, look: &Look, ul: &lointain_ui::Look, bp: Bp) -> El {
    let r = row().key(key).center().cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            s.select_browser_tab(id);
            s.bar.after_choose(s.autoplay, &s.look);
            tx.blur();
            tx.instant();
        })
        .child(site_mark(variant, tint, look, 20.0));
    // The browser's tile, three to a row; shorter on phones.
    let r = ui_sidebar::pin_tile(r, ul, look.t.radius.control, false).w(0.0).grow(1.0);
    let r = if bp.phone() { r.h(32.0) } else { r };
    if active { ui_sidebar::pin_active(r, ul, None) } else { r.hover_fill(ui_sidebar::pin_hover(ul)) }
}

/// A sidebar tab row: the selected tab is a crisp white pill with a soft shadow.
fn tab_row(key: String, id: lointain_core::TabId, title: &str, variant: usize, active: bool, tint: rune::Color, look: &Look, ul: &lointain_ui::Look, bp: Bp) -> El {
    // The browser's tab row; shorter on phones, where the mark slot's room goes to the title.
    let row_h = if bp.phone() { 28.0 } else { ul.t.layout.row_height };
    let r = ui_sidebar::tab_row(row_h, look.t.radius.control).key(key)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            s.select_browser_tab(id);
            s.bar.after_choose(s.autoplay, &s.look);
            tx.blur();
            tx.instant();
        })
        .child(if bp.phone() { el() } else { ui_sidebar::mark_spacer() })
        .child(ui_sidebar::tab_body(
            site_mark(variant, tint, look, 16.0),
            title,
            ui_sidebar::title_font(ul, active),
            ui_sidebar::title_ink(ul, if active { TitleInk::Strong } else { TitleInk::Rest }),
        ));
    ui_sidebar::tab_row_fill(r, ul, if active { RowFill::Active } else { RowFill::Rest })
}

/// Real Air-quiet editorial copy and structured rows for every demo page (plus a clean neutral
/// fallback for arbitrary searches or URLs — never showing GNU text under another site's name).
pub struct PageContent {
    pub nav: [String; 3],
    pub summary: String,
    pub left_tag: String,
    pub left_title: String,
    pub rows: [(String, String); 3],
    pub right_top_title: String,
    pub right_top_sub: String,
    pub right_bot_title: String,
    pub right_bot_sub: String,
}

fn owned_page(
    nav: [&str; 3],
    summary: &str,
    left_tag: &str,
    left_title: &str,
    rows: [(&str, &str); 3],
    right_top: (&str, &str),
    right_bot: (&str, &str),
) -> PageContent {
    PageContent {
        nav: nav.map(str::to_owned),
        summary: summary.to_owned(),
        left_tag: left_tag.to_owned(),
        left_title: left_title.to_owned(),
        rows: rows.map(|(a, b)| (a.to_owned(), b.to_owned())),
        right_top_title: right_top.0.to_owned(),
        right_top_sub: right_top.1.to_owned(),
        right_bot_title: right_bot.0.to_owned(),
        right_bot_sub: right_bot.1.to_owned(),
    }
}

pub fn page_content(title: &str, host: &str) -> PageContent {
    match title {
        "GNU Project" => owned_page(
            ["About", "Philosophy", "Software"],
            "The GNU operating system — free software developed since 1983.",
            "FREE SOFTWARE",
            "Four essential freedoms",
            [("01", "Run the program as you wish"), ("02", "Study and change the source"), ("03", "Redistribute copies freely")],
            ("GNU Emacs", "Extensible text editor"),
            ("Documentation", "Manuals & Texinfo guides"),
        ),
        "GNU Emacs" => owned_page(
            ["Download", "Manual", "News"],
            "An extensible, customizable, free/libre text editor — and more.",
            "RELEASE",
            "Emacs 30 · Native compilation",
            [("Elisp", "Inspect and edit live state"), ("Org", "Notes, agendas & outlines"), ("Magit", "Keyboard-driven Git client")],
            ("Guided tour", "Core keybindings"),
            ("Package archive", "GNU ELPA & NonGNU"),
        ),
        "Philosophy of the GNU Project" => owned_page(
            ["Essays", "Licenses", "FAQ"],
            "Why free software matters for users who want control of their computing.",
            "ESSAYS",
            "What is Free Software?",
            [("Freedom", "Free as in speech, not price"), ("Copyleft", "GPL keeps derivatives free"), ("Community", "Shared tools built in the open")],
            ("GNU GPLv3", "License text & guide"),
            ("Translations", "Over 40 languages"),
        ),
        "Zoom Earth" => owned_page(
            ["Satellite", "Radar", "Wind"],
            "Live weather satellite map updated every ten minutes.",
            "LIVE SATELLITE",
            "Paris · 48.85° N, 2.35° E",
            [("Sky", "Clear · 14% high cirrus"), ("Wind", "12 km/h WNW"), ("Pressure", "1018 hPa · steady")],
            ("Precipitation", "Dry for the next 6 h"),
            ("Temperature", "16° C · feels like 15°"),
        ),
        "Rust" => owned_page(
            ["Install", "Learn", "Crates"],
            "A language empowering everyone to build reliable and efficient software.",
            "TOOLCHAIN",
            "Zero-cost memory safety",
            [("fn main()", "println!(\"hello, world\");"), ("cargo test", "Built-in test runner"), ("clippy", "Lints in the toolchain")],
            ("Docs.rs", "API docs for every crate"),
            ("The Book", "Guided language manual"),
        ),
        "Lointain" => owned_page(
            ["Features", "Build", "GitHub"],
            "A minimal, keyboard-first browser for macOS built with Rune and Chromium.",
            "COMMAND BAR",
            "Everything a ⌘T away",
            [("0 ms idle", "Zero redraws while reading"), ("< 0.5 ms", "Average poll frame share"), ("Air look", "Per-space colour & glass")],
            ("macOS preview", "Build from source"),
            ("Open source", "Rust workspace on GitHub"),
        ),
        "Rune" => owned_page(
            ["Crates", "Examples", "Docs"],
            "A GPU-rendered Rust UI toolkit with native macOS and WebGPU backends.",
            "ARCHITECTURE",
            "Direct GPU layout & motion",
            [("Layout", "Single-pass flex & text"), ("Springs", "Interruptible motion"), ("Web", "Static HTML + WebGPU")],
            ("Headless", "Snapshot & tree inspection"),
            ("Accessibility", "Native & web mirror"),
        ),
        "Hacker News" => owned_page(
            ["New", "Past", "Show"],
            "Links and discussion for programmers, founders and builders.",
            "FRONT PAGE",
            "Top stories today",
            [("1.", "Show HN: Keyboard-first browser in Rust"), ("2.", "Notes on 120 Hz scroll scheduling"), ("3.", "Writing fast headless UI tests")],
            ("Show HN", "Projects by readers"),
            ("Ask HN", "Technical discussions"),
        ),
        "Docs.rs" => owned_page(
            ["Releases", "Crates", "Rust"],
            "Automatically built documentation for every published Rust crate.",
            "CRATE INDEX",
            "Search modules & traits",
            [("lointain-core", "Browser model & ranker"), ("rune", "Element builders & runtime"), ("rune-motion", "Springs & transitions")],
            ("Recent builds", "Latest crate docs"),
            ("Targets", "macOS, Linux & wasm32"),
        ),
        "Figma" => owned_page(
            ["Recents", "Drafts", "Library"],
            "Design files and component tokens for the Air browser interface.",
            "WORK FILE",
            "Air · Window & Sidebar",
            [("Frame", "Pastel space wash + glass"), ("Page", "Solid white rounded sheet"), ("Tabs", "White pill + soft shadow")],
            ("Tokens", "6 Air space swatches"),
            ("Type scale", "Inter 400 · 500 · 600"),
        ),
        "Linear" => owned_page(
            ["Inbox", "Active", "Roadmap"],
            "Issue tracking for Lointain's active macOS milestones.",
            "CYCLE 12",
            "Active issues · Work",
            [("LNT-41", "Air per-space colours & glass"), ("LNT-44", "Marketing site Air redesign"), ("LNT-48", "Folder colours in the bar")],
            ("In review", "2 pull requests open"),
            ("Perf gate", "All budgets green"),
        ),
        "GitHub" => owned_page(
            ["Code", "PRs", "Actions"],
            "Wysnard/lointain — minimal keyboard-first macOS browser.",
            "REPOSITORY",
            "crates/ · site/ · verify/",
            [("main", "Keyboard-first concept copy"), ("#15", "Finish appearance rework"), ("CI", "Tests, static check & deploy")],
            ("Language", "Rust · 12k lines"),
            ("Workflows", "Cloudflare Pages deploy"),
        ),
        "Air Redesign" => owned_page(
            ["Tokens", "Spaces", "Glass"],
            "One light look for Lointain: pastel frames and solid white pages.",
            "AIR SPEC",
            "Per-space pastel frame",
            [("Palette", "6 swatches or any #hex"), ("Glass", "None, low, medium, high"), ("Surface", "Page always stays solid")],
            ("Contrast", "#171717 ink on white"),
            ("Type", "Inter 400 to 600"),
        ),
        "Perf Budgets" => owned_page(
            ["Gate", "Audit", "Ledger"],
            "Frame-time limits enforced on every commit alongside live scroll audits.",
            "PERFORMANCE",
            "16.6 ms frame at 60 fps",
            [("Idle", "0 redraws & 0 engine calls"), ("Poll", "< 0.5 ms average per frame"), ("200 tabs", "< 3 ms full UI redraw")],
            ("Live audit", "120 Hz scroll + 60 fps video"),
            ("Ledger", "verify/perf-ledger.tsv"),
        ),
        "Release Notes" => owned_page(
            ["Latest", "Engine", "Keys"],
            "Recent changes across Lointain's command bar, splits and appearance.",
            "CHANGELOG",
            "Preview milestones",
            [("Air", "Per-space colours & transparency"), ("Splits", "Side-by-side & stacked pages"), ("Private", "Isolated cookie jar space")],
            ("Latest", "Ask your agent with ⌥↵"),
            ("Platform", "Apple silicon macOS"),
        ),
        _ => PageContent {
            nav: ["All".into(), "Pages".into(), "Docs".into()],
            summary: format!("Showing results for \"{title}\" on {host}."),
            left_tag: host.to_uppercase(),
            left_title: title.to_owned(),
            rows: [
                ("01".into(), format!("{title} — overview")),
                ("02".into(), format!("Documentation & guides on {host}")),
                ("03".into(), format!("Related pages for \"{title}\"")),
            ],
            right_top_title: host.to_owned(),
            right_top_sub: "Opened from command bar".into(),
            right_bot_title: "Return to bar".into(),
            right_bot_sub: "Click address or press /".into(),
        },
    }
}

/// The mock Lointain window in Air: pastel space frame with clean frosted translucency,
/// Arc-style pinned tiles, white-pill active tab, real spaces from `Demo::browser`, real
/// editorial white page card and the live `rune::text_input` command bar over it.
fn window(s: &State, cx: &Cx<State>, look: &Look, bp: Bp) -> El {
    let w = cx.layout_size("window").map_or(1048.0, |[w, _]| w);
    let h = if bp.phone() { 392.0 } else { 404.0 };
    let side_w = if bp.narrow() { 122.0 } else if bp.phone() { 132.0 } else { 220.0 };
    let gutter = look.t.layout.gutter;
    let b = &s.demo.browser;
    let active_space = &b.spaces[s.active_space.min(b.spaces.len().saturating_sub(1))];
    let space_tint = look.space(s.space_idx);
    let ul = look.browser(s.space_idx);
    let frame_bg = s.frame_fill();

    // Top window chrome inside sidebar: traffic lights + subtle nav glyphs.
    let lights = row().key("lights").w_full().h(if bp.phone() { 18.0 } else { 24.0 }).px(6.0).center_y().gap(6.0)
        .child(el().size(9.5, 9.5).radius(4.75).fill(look.wash(0.16)))
        .child(el().size(9.5, 9.5).radius(4.75).fill(look.wash(0.16)))
        .child(el().size(9.5, 9.5).radius(4.75).fill(look.wash(0.16)))
        .child(spacer())
        .child(text("‹").font(TextStyle::new(14.0, 400.0)).color(look.ink.alpha(0.45)))
        .child(text("›").font(TextStyle::new(14.0, 400.0)).color(look.ink.alpha(0.25)));

    // Clickable address pill: reopens and focuses the command bar anytime (like ⌘L in Lointain).
    let addr = row().key("address").role("button").label("Open command bar")
        .w_full().h(if bp.phone() { 26.0 } else { 28.0 }).px(10.0).gap(6.0).center_y()
        .radius(look.t.radius.control).fill(look.wash(0.06))
        .cursor(Cursor::Pointer).hover(look.wash(0.09))
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.bar.enter_interactive();
            tx.focus(BAR_INPUT, false);
            tx.instant();
        })
        .child(text(s.bar.host.clone()).font(TextStyle::new(12.0, 400.0)).color(look.ink.alpha(0.78)).truncate().grow(1.0).min_w(0.0));

    // Space title row backed by the demo browser's real spaces ("Personal" / "Work").
    let space_head = row().key("space-name").w_full().h(18.0).px(6.0).gap(6.0).center_y()
        .child(el().size(7.0, 7.0).radius(3.5).fill(space_tint))
        .child(text(active_space.name.to_uppercase()).font(TextStyle::new(12.0, 500.0).tracking(0.4)).color(look.ink.alpha(0.68)).truncate().grow(1.0).min_w(0.0));

    // Arc-style pinned tiles from the active space's real pinned tabs.
    let mut pins = row().key("pins").w_full().gap(5.0);
    for (i, &id) in active_space.pinned.iter().take(3).enumerate() {
        let variant = (i + s.active_space * 3) % 6;
        let is_active = s.active_tab == Some(id);
        pins = pins.child(pin_tile(format!("pin-{i}"), id, variant, is_active, look.space((i + s.active_space) % 6), look, &ul, bp));
    }

    // Real sidebar tabs from the active space: highlights the selected tab in place with zero
    // duplicates; if a history/search page was opened, shows its title on the active slot.
    let chosen = s.bar.page.clone();
    let pin_active = s.active_tab.is_some_and(|id| active_space.pinned.contains(&id));
    let mut tabs = col().key("tabs").w_full().gap(2.0)
        .max_h(if bp.phone() { 30.0 } else { 180.0 })
        .clip_rounded(0.0);
    for (i, &id) in active_space.tabs.iter().take(3).enumerate() {
        if let Some(tab) = b.tab(id) {
            let is_active = !pin_active && s.active_tab == Some(id);
            let label = if is_active { chosen.as_str() } else { tab.title.as_str() };
            let variant = (3 + i + s.active_space) % 6;
            let tint = if is_active { space_tint } else { look.space((i + 2 + s.active_space) % 6) };
            tabs = tabs.child(tab_row(format!("tab-{i}"), id, label, variant, is_active, tint, look, &ul, bp));
        }
    }

    // Bottom spaces strip: real spaces in Demo::browser (Personal and Work), keyboard focusable
    // with 44×44 touch targets and generous separation before "+".
    let mut spaces = row().key("spaces").role("group").label("Browser spaces").w_full().h(44.0).gap(0.0).center_y();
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
                .size(44.0, 44.0).radius(22.0).center()
                .cursor(Cursor::Pointer).hover(look.wash(0.06))
                .on_press(move |s: &mut State| s.select_browser_space(i))
                .child(dot),
        );
    }
    spaces = spaces.child(text("+").font(TextStyle::new(13.0, 400.0)).color(look.muted).ml(8.0).a11y_hidden());

    let sidebar = col().key("side").w(side_w).min_w(side_w).clip_soft(0.0).h_full()
        .pt(2.0).pb(0.0).px(if bp.phone() { 4.0 } else { 6.0 }).gap(if bp.phone() { 5.0 } else { 7.0 })
        .child(lights.a11y_hidden())
        .child(addr)
        .child(space_head.a11y_hidden())
        .child(pins.a11y_hidden())
        .child(el().key("side-line").w_full().h(1.0).fill(look.wash(0.08)).a11y_hidden())
        .child(tabs.a11y_hidden())
        .child(spacer())
        .child(spaces);

    // Pure white page card inside the pastel Air frame: real editorial content + structured rows
    // for every demo page (zero empty grey boxes or leaked GNU copy).
    let pc = page_content(&chosen, &s.bar.host);
    let content_rows = col().w_full().gap(5.0).mt(4.0)
        .child(row().w_full().px(9.0).py(6.0).gap(8.0).radius(7.0).fill(look.page).border(1.0, look.wash(0.05)).center_y()
            .child(text(pc.rows[0].0.clone()).font(TextStyle::new(12.0, 500.0)).color(look.ink.alpha(0.7)).truncate())
            .child(text(pc.rows[0].1.clone()).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate().grow(1.0).min_w(0.0)))
        .child(row().w_full().px(9.0).py(6.0).gap(8.0).radius(7.0).fill(look.page).border(1.0, look.wash(0.05)).center_y()
            .child(text(pc.rows[1].0.clone()).font(TextStyle::new(12.0, 500.0)).color(look.ink.alpha(0.7)).truncate())
            .child(text(pc.rows[1].1.clone()).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate().grow(1.0).min_w(0.0)))
        .child(row().w_full().px(9.0).py(6.0).gap(8.0).radius(7.0).fill(look.page).border(1.0, look.wash(0.05)).center_y()
            .child(text(pc.rows[2].0.clone()).font(TextStyle::new(12.0, 500.0)).color(look.ink.alpha(0.7)).truncate())
            .child(text(pc.rows[2].1.clone()).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate().grow(1.0).min_w(0.0)));

    let left_card = col().w_full().min_w(0.0).grow(if bp.phone() { 1.0 } else { 1.35 }).h_full()
        .padding(if bp.phone() { 10.0 } else { 14.0 }).gap(4.0)
        .radius(look.t.radius.control + 2.0).clip_rounded(look.t.radius.control + 2.0).fill(look.card)
        .child(text(pc.left_tag).font(TextStyle::new(12.0, 500.0)).color(look.muted).wrap())
        .child(text(pc.left_title).font(TextStyle::new(if bp.phone() { 13.0 } else { 13.5 }, 500.0)).color(look.ink).wrap())
        .child(content_rows);

    let right_cards = col().w(0.0).min_w(0.0).grow(if bp.phone() { 0.0 } else { 0.95 })
        .h(0.0)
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
        .child(text(pc.nav[0].clone()).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate())
        .child(text(pc.nav[1].clone()).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate())
        .child(text(pc.nav[2].clone()).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate());

    let card = col().key("card").grow(1.0).min_w(0.0).h_full()
        .fill(look.page).radius(look.t.radius.page).clip_rounded(look.t.radius.page)
        .shadow(look.t.shadows.page.y, look.t.shadows.page.blur, look.page_shadow)
        .padding(if bp.phone() { 14.0 } else { 20.0 }).gap(5.0)
        .child(row().key("card-kicker").w_full().gap(10.0).center_y()
            .child(row().gap(6.0).center_y().min_w(0.0)
                .child(el().size(6.0, 6.0).radius(3.0).fill(space_tint))
                .child(text(s.bar.host.clone()).font(TextStyle::new(12.0, 500.0)).color(look.ink.alpha(0.75)).truncate()))
            .child(spacer())
            .child(page_nav))
        .child(text(chosen).key("card-title").font(TextStyle::new(if bp.phone() { 17.0 } else { 20.0 }, 500.0).lh(if bp.phone() { 22.0 } else { 25.0 }).tracking(-0.3)).color(look.ink).wrap().mt(1.0))
        .child(text(pc.summary).key("card-summary").font(TextStyle::new(12.5, 400.0).lh(17.5)).color(look.muted).wrap())
        .child(card_grid);

    // Center the command bar over the white page card on tablet/desktop, matching static and canvas.
    let (bar_w, bar_x, bar_y) = if bp.phone() {
        let bw = (w - 2.0 * gutter - 12.0).min(288.0).max(180.0);
        let bx = ((w - bw) / 2.0).max(gutter);
        (bw, bx, 166.0)
    } else {
        let card_x = gutter + side_w + gutter;
        let card_w = (w - card_x - gutter).max(240.0);
        let bw = (card_w - 48.0).min(460.0).max(240.0);
        let bx = card_x + ((card_w - bw) / 2.0).max(0.0);
        (bw, bx, 96.0)
    };

    // Clean, frosted light backing behind the tinted Air frame (no hard-edged blobs slicing the
    // sidebar), so Blue reads unmistakably pastel blue and transparency smoothly aerates the frame.
    let win_r = look.t.radius.page + gutter;
    el().key("window").w_full().h(h).radius(win_r).clip_rounded(win_r)
        .fill(look.page)
        .border(1.0, look.wash(0.08))
        .shadow(22.0, 60.0, look.wash(0.14))
        .role("region")
        .label("Interactive Lointain Air window demo")
        .child(el().key("win-backdrop").w_full().h_full().fill(look.card.alpha(0.55)).a11y_hidden().absolute(0.0, 0.0))
        .child(
            row().key("window-frame").w_full().h_full().padding(gutter).gap(gutter)
                .fill(frame_bg)
                .child(sidebar)
                .child(card.a11y_hidden())
                .child(bar(s, look, &ul, bp, bar_w).absolute(bar_x, bar_y)),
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
            .mt(if bp.phone() { 6.0 } else { 8.0 }));
    let copy_col = col().key("hero-copy").items_start().min_w(0.0)
        .child(text("Lointain is a minimal browser for macOS that you drive from one command bar, for people who would rather type than click. Real Chromium draws the page and runs unpacked Chrome extensions. Press ⌥↵ instead of ↵ to hand a task to your own agent: Lointain runs the Claude Code you already have, in your Space, with the accounts you are signed in to there.")
            .key("lede").font(bp.lede()).color(look.muted).wrap().selectable(true).max_w(MEASURE))
        .child(row().key("actions").flex_wrap().gap(10.0).mt(if bp.phone() { 12.0 } else { 14.0 })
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
        .padding(if bp.phone() { 10.0 } else { 16.0 })
        .radius(if bp.phone() { 16.0 } else { 22.0 })
        .fill(look.card)
        .border(1.0, look.wash(0.05))
        .shadow(20.0, 64.0, look.wash(0.08))
        .on_visible(move |s: &mut State, on: bool, _tx: &mut Tx| s.bar.visible(on && autoplay, reduced))
        .child(window(s, cx, look, bp));

    col().key("hero").w_full()
        .pt(if bp.phone() { 6.0 } else { 8.0 })
        .pb(if bp.phone() { 40.0 } else { 60.0 })
        .gap(if bp.phone() { 12.0 } else { 16.0 })
        .child(words)
        .child(stage)
}
