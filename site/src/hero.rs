//! The hero: the claim and a wide Air-styled mock Lointain window whose command bar opens, types
//! and picks a result on rune-motion springs. The results come from the browser's own ranker
//! (`lointain_core::commands::rank`) over a demo session with spaces, Arc-style pinned tiles and
//! regular tabs, so the bar shows what the app would. Under reduced motion, and in the static
//! export, it rests open on its first query.

use lointain_core::Browser;
use lointain_core::commands::{HistoryEntry, Item, Kind, Sources, Target, rank};
use rune::{Cursor, Cx, El, Span, TextStyle, Tx, col, el, rich, row, spacer, text};
use rune_motion::{Animated, Spring};

use crate::State;
use crate::look::{Bp, Look, MEASURE};
use crate::script::{self, Beat};
use crate::ui::{Button, button, tag};

/// Result rows the bar shows.
const ROWS: usize = 5;

/// A demo session: Lointain's first run with spaces, pinned tiles, open tabs and history.
pub struct Demo {
    pub browser: Browser,
    pub history: Vec<HistoryEntry>,
}

impl Demo {
    pub fn new() -> Demo {
        let mut browser = Browser::first_run(&["Personal".into(), "Work".into()]);
        let space = browser.current().id;
        let pinned = [
            ("https://github.com/anomalyco/rune", "Rune"),
            ("https://news.ycombinator.com/", "Hacker News"),
            ("https://docs.rs/", "Docs.rs"),
        ];
        for (url, title) in pinned {
            if let Ok(id) = browser.new_tab(space, url) {
                if let Some(tab) = browser.tab_mut(id) {
                    tab.title = title.into();
                }
                let _ = browser.pin(id);
            }
        }
        let regular = [
            ("https://www.gnu.org/", "GNU Project"),
            ("https://www.rust-lang.org/", "Rust"),
            ("https://lointain.app/", "Lointain"),
        ];
        for (url, title) in regular {
            if let Ok(id) = browser.new_tab(space, url) {
                if let Some(tab) = browser.tab_mut(id) {
                    tab.title = title.into();
                }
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
    /// What the page card and active tab show: the last real page opened (never a command name).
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

    /// Steps the script to `t`. Returns (changed, moving, next wake in seconds, toggled_space).
    pub fn tick(&mut self, t: f64, demo: &Demo, look: &Look) -> (bool, bool, Option<f64>, bool) {
        self.now = t;
        if !self.playing {
            return (false, false, None, false);
        }
        let start = *self.start.get_or_insert(t);
        let local = t - start;
        let beat = script::beat(local);
        let mut changed = false;
        let mut toggled_space = false;
        if beat != self.beat {
            if beat.open != self.beat.open {
                self.open.animate_to(if beat.open { 1.0 } else { 0.0 }, Bar::open_spring(look), t);
            }
            if beat.sel != self.beat.sel {
                self.sel.animate_to(beat.sel as f32, Spring::new(0.22, 0.0), t);
            }
            if beat.chosen && !self.beat.chosen {
                if let Some(item) = demo.rank(&beat.text()).get(beat.sel) {
                    match item.kind {
                        Kind::Tab | Kind::History | Kind::Open | Kind::Search => {
                            self.page = item.title.clone();
                            self.host = host_of(item, &demo.browser);
                        }
                        Kind::Command | Kind::Space => {
                            // Commands act on the browser rather than replacing the page card with
                            // the command's own label: "New space" cycles the demo's space tint.
                            toggled_space = true;
                        }
                    }
                }
            }
            self.beat = beat;
            changed = true;
        }
        let moving = !self.open.is_settled(t) || !self.sel.is_settled(t);
        let wait = if moving { 0.0 } else { (script::next_change(local) - local).max(0.0) };
        (changed || moving, moving, Some(wait), toggled_space)
    }

    fn open_now(&self) -> f32 {
        self.open.sample(self.now).clamp(0.0, 1.2)
    }
    fn sel_now(&self) -> f32 {
        self.sel.sample(self.now)
    }
}

/// `title` with the ranker's hit letters in ink and the rest muted, truncated cleanly on narrow rows.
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
    rich(item.title.clone(), spans).font(look.ui_medium()).color(look.muted).truncate().grow(1.0).min_w(0.0)
}

fn kind_mark(item: &Item, look: &Look, i: usize) -> El {
    let glyph = match item.kind {
        Kind::Tab => "◐",
        Kind::Open | Kind::Search => "↗",
        Kind::History => "↺",
        Kind::Command => "⌘",
        Kind::Space => "●",
    };
    el().key(format!("mark-{i}")).size(22.0, 22.0).radius(6.0).fill(look.wash(0.05)).center()
        .child(text(glyph).font(TextStyle::new(12.0, 500.0)).color(look.ink.alpha(0.75)))
}

/// The Air command bar floating over the page: white surface, hairline edge, deep soft shadow.
fn bar(s: &State, look: &Look, bp: Bp, width: f32) -> El {
    let b = &s.bar;
    let query = b.beat.text();
    let items = s.demo.rank(&query);
    let row_h = if bp.phone() { 30.0 } else { look.t.layout.row_height };
    let input_h = if bp.phone() { 40.0 } else { 46.0 };
    let foot_h = if bp.phone() { 26.0 } else { 30.0 };
    let row_gap = if bp.narrow() { 6.0 } else { 10.0 };
    let sub_max = if bp.narrow() { 74.0 } else { 180.0 };
    let open = b.open_now();
    let input = row().key("bar-input").w_full().h(input_h).px(14.0).gap(10.0).center_y()
        .child(text("›").font(TextStyle::new(16.0, 500.0)).color(look.ink))
        .child(if query.is_empty() {
            text("Search, open a tab or run a command").key("bar-text").font(look.ui()).color(look.muted).truncate().grow(1.0).min_w(0.0)
        } else {
            text(query.clone()).key("bar-text").font(look.ui_medium()).color(look.ink)
        })
        .child(el().key("caret").size(1.5, 17.0).fill(look.accent).ml(-8.0))
        .child(spacer())
        .child(row().key("bar-hint").h(22.0).px(6.0).center_y().radius(5.0).border(1.0, look.line)
            .child(text("⌘T").font(TextStyle::new(12.0, 500.0)).color(look.muted)));
    let mut rows = col().key("bar-rows").w_full().py(6.0);
    let sel_y = 6.0 + b.sel_now() * row_h;
    rows = rows.child(
        el().key("bar-sel").w((width - 12.0).max(0.0)).h(row_h).radius(look.t.radius.control)
            .fill(if b.beat.chosen { look.wash(0.11) } else { look.wash(0.055) })
            .absolute(6.0, sel_y)
            .opacity(if items.is_empty() { 0.0 } else { 1.0 }),
    );
    for i in 0..ROWS {
        let r = row().key(format!("row-{i}")).w_full().h(row_h).px(if bp.narrow() { 10.0 } else { 12.0 }).gap(row_gap).center_y();
        rows = rows.child(match items.get(i) {
            Some(item) => r
                .child(kind_mark(item, look, i))
                .child(hit_text(item, look))
                .child(text(item.subtitle.clone()).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate().min_w(0.0).max_w(sub_max)),
            None => r,
        });
    }
    let foot = row().key("bar-foot").w_full().h(foot_h).px(if bp.narrow() { 10.0 } else { 14.0 }).gap(if bp.narrow() { 10.0 } else { 14.0 }).center_y().fill(look.wash(0.025))
        .child(text("↑↓ move").font(TextStyle::new(12.0, 400.0)).color(look.muted))
        .child(text("↵ open").font(TextStyle::new(12.0, 400.0)).color(look.muted))
        .child(text("esc close").font(TextStyle::new(12.0, 400.0)).color(look.muted));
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

/// A small monogram favicon badge, matching Air's fallback icons (minimum 12px text).
fn monogram(letter: &str, tint: rune::Color, look: &Look, box_size: f32) -> El {
    row().size(box_size, box_size).radius((box_size * 0.28).round()).fill(tint.alpha(0.24)).center()
        .child(text(letter.to_owned()).font(TextStyle::new(12.0, 600.0)).color(look.ink.alpha(0.78)))
}

/// An Arc-style pinned tile in the sidebar grid.
fn pin_tile(key: String, letter: &str, tint: rune::Color, look: &Look, bp: Bp) -> El {
    let h = if bp.phone() { 34.0 } else { 38.0 };
    row().key(key).w(0.0).grow(1.0).h(h).radius(look.t.radius.control + 1.0)
        .fill(look.wash(0.06)).center()
        .child(monogram(letter, tint, look, 22.0))
}

/// A sidebar tab row: the selected tab is a crisp white pill with a soft shadow.
fn tab_row(key: String, title: &str, letter: &str, active: bool, tint: rune::Color, look: &Look, bp: Bp) -> El {
    let px = if bp.phone() { 6.0 } else { 8.0 };
    let gap = if bp.phone() { 6.0 } else { 8.0 };
    let row_h = if bp.phone() { 30.0 } else { look.t.layout.row_height - 2.0 };
    let r = row().key(key).w_full().h(row_h).px(px).gap(gap).center_y()
        .radius(look.t.radius.control)
        .child(monogram(letter, tint, look, 18.0))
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

/// The mock Lointain window in Air: pastel space frame with live transparency over a subtle
/// backdrop, Arc-style pinned tiles, white-pill active tab, real spaces from `Demo::browser`,
/// pure white page card and the floating command bar over it.
fn window(s: &State, cx: &Cx<State>, look: &Look, bp: Bp) -> El {
    let w = cx.layout_size("window").map_or(920.0, |[w, _]| w);
    let h = if bp.phone() { 434.0 } else { 456.0 };
    let side_w = if bp.narrow() { 114.0 } else if bp.phone() { 132.0 } else { 224.0 };
    let gutter = look.t.layout.gutter;
    let b = &s.demo.browser;
    let space = b.current();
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

    // Arc-style pinned tiles (backed by the Demo browser's pinned tabs).
    let mut pins = row().key("pins").w_full().gap(5.0);
    for (i, &id) in space.pinned.iter().take(3).enumerate() {
        let letter = b.tab(id)
            .and_then(|t| t.title.chars().next())
            .map(|c| c.to_ascii_uppercase().to_string())
            .unwrap_or_default();
        pins = pins.child(pin_tile(format!("pin-{i}"), &letter, look.space(i), look, bp));
    }

    // Active tab as a crisp white pill, followed by the remaining tabs. On phones the list clips
    // cleanly at the active tab height so lower rows stay in the exported HTML for desktop while
    // never peeking half-sliced behind the mobile command bar.
    let chosen = s.bar.page.clone();
    let chosen_letter = chosen.chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_else(|| "G".into());
    let mut tabs = col().key("tabs").w_full().gap(2.0)
        .max_h(if bp.phone() { 32.0 } else { 220.0 })
        .clip_rounded(0.0)
        .child(tab_row("tab-page".into(), &chosen, &chosen_letter, true, space_tint, look, bp));
    for (i, &id) in space.tabs.iter().skip(1).enumerate() {
        if let Some(tab) = b.tab(id) {
            let letter = tab.title.chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default();
            tabs = tabs.child(tab_row(format!("tab-{i}"), &tab.title, &letter, false, look.space(i + 2), look, bp));
        }
    }

    // Bottom spaces strip: shows the real spaces in Demo::browser (Personal and Work) plus a "+".
    let mut spaces = row().key("spaces").w_full().h(26.0).px(4.0).gap(6.0).center_y();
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
                .size(20.0, 20.0).radius(10.0).center()
                .cursor(Cursor::Pointer).hover(look.wash(0.06))
                .on_press(move |s: &mut State| s.select_browser_space(i))
                .child(dot),
        );
    }
    spaces = spaces.child(text("+").font(TextStyle::new(13.0, 400.0)).color(look.muted).ml(2.0));

    let sidebar = col().key("side").w(side_w).min_w(side_w).clip_soft(0.0).h_full()
        .pt(4.0).pb(4.0).px(if bp.phone() { 4.0 } else { 6.0 }).gap(if bp.phone() { 5.0 } else { 8.0 })
        .child(lights)
        .child(addr)
        .child(space_head)
        .child(pins)
        .child(el().key("side-line").w_full().h(1.0).fill(look.wash(0.08)))
        .child(tabs)
        .child(spacer())
        .child(spaces);

    // Pure white page card inside the pastel Air frame: calm editorial page structure behind the bar.
    let card_grid = row().key("card-media").w_full().min_w(0.0).grow(1.0).mt(10.0).gap(if bp.phone() { 8.0 } else { 10.0 })
        .child(col().w(0.0).min_w(0.0).grow(1.25).h_full().padding(if bp.phone() { 10.0 } else { 14.0 }).gap(8.0)
            .radius(look.t.radius.control + 2.0).clip_rounded(look.t.radius.control + 2.0).fill(look.card)
            .child(el().w_full().max_w(64.0).h(6.0).radius(3.0).fill(space_tint.alpha(0.55)))
            .child(el().w_full().max_w(180.0).h(8.0).radius(4.0).fill(look.wash(0.11)))
            .child(el().w_full().max_w(140.0).h(6.0).radius(3.0).fill(look.wash(0.06)))
            .child(spacer())
            .child(el().w_full().h(52.0).radius(6.0).fill(look.surface)))
        .child(col().w(0.0).min_w(0.0).grow(1.0).h_full().gap(if bp.phone() { 8.0 } else { 10.0 })
            .child(col().w_full().min_w(0.0).grow(1.0).padding(if bp.phone() { 8.0 } else { 12.0 }).gap(6.0)
                .radius(look.t.radius.control + 2.0).clip_rounded(look.t.radius.control + 2.0).fill(look.card)
                .child(el().w_full().max_w(48.0).h(6.0).radius(3.0).fill(look.wash(0.10)))
                .child(el().w_full().h(6.0).radius(3.0).fill(look.wash(0.055))))
            .child(col().w_full().min_w(0.0).grow(1.0).padding(if bp.phone() { 8.0 } else { 12.0 }).gap(6.0)
                .radius(look.t.radius.control + 2.0).clip_rounded(look.t.radius.control + 2.0).fill(look.card)
                .child(el().w_full().max_w(56.0).h(6.0).radius(3.0).fill(look.wash(0.10)))
                .child(el().w_full().h(6.0).radius(3.0).fill(look.wash(0.055)))));

    let card = col().key("card").grow(1.0).min_w(0.0).h_full()
        .fill(look.page).radius(look.t.radius.page).clip_rounded(look.t.radius.page)
        .shadow(look.t.shadows.page.y, look.t.shadows.page.blur, look.page_shadow)
        .padding(if bp.phone() { 14.0 } else { 24.0 }).gap(8.0)
        .child(row().key("card-kicker").gap(6.0).center_y()
            .child(el().size(6.0, 6.0).radius(3.0).fill(space_tint))
            .child(text(s.bar.host.clone()).font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate()))
        .child(text(chosen).key("card-title").font(TextStyle::new(if bp.phone() { 17.0 } else { 21.0 }, 500.0).lh(if bp.phone() { 22.0 } else { 26.0 }).tracking(-0.3)).color(look.ink).wrap())
        .child(el().w_full().max_w(260.0).h(7.0).radius(3.5).fill(look.wash(0.065)))
        .child(el().w_full().max_w(380.0).h(7.0).radius(3.5).fill(look.wash(0.05)).mt(4.0))
        .child(card_grid);

    // On desktop, center the command bar over the white page card so the entire Air sidebar stays
    // unobstructed; on phone, place it cleanly in the gap right below the active white-pill tab.
    let (bar_w, bar_x, bar_y) = if bp.phone() {
        let bw = (w - 2.0 * gutter - 12.0).min(288.0).max(180.0);
        let bx = ((w - bw) / 2.0).max(gutter);
        (bw, bx, 168.0)
    } else {
        let card_x = gutter + side_w + gutter;
        let card_w = (w - card_x - gutter).max(240.0);
        let bw = (card_w - 48.0).min(460.0).max(240.0);
        let bx = card_x + ((card_w - bw) / 2.0).max(0.0);
        (bw, bx, 96.0)
    };

    // Subtle tonal backdrop behind the translucent Air frame so switching transparency levels
    // (none -> low -> medium -> high) visibly changes the frame glass while the page stays solid.
    let win_r = look.t.radius.page + gutter;
    el().key("window").w_full().h(h).radius(win_r).clip_rounded(win_r)
        .fill(look.card)
        .border(1.0, look.wash(0.08))
        .shadow(22.0, 60.0, look.wash(0.14))
        .role("image")
        .label("Lointain in Air: pastel frame, pinned tiles, white-pill tab, white page, command bar.")
        .child(el().key("win-back-a").size(340.0, 340.0).radius(170.0).fill(look.space(4).alpha(0.26)).absolute(-80.0, -90.0).a11y_hidden())
        .child(el().key("win-back-b").size(300.0, 300.0).radius(150.0).fill(look.space(2).alpha(0.22)).absolute(80.0, 190.0).a11y_hidden())
        .child(
            row().key("window-frame").w_full().h_full().padding(gutter).gap(gutter)
                .fill(frame_bg)
                // The picture's words are the label; what it draws is not page text.
                .child(sidebar.a11y_hidden())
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
            .mt(if bp.phone() { 6.0 } else { 12.0 }));
    let copy_col = col().key("hero-copy").items_start().min_w(0.0)
        .child(text("Lointain is a minimal browser for macOS that you drive from one command bar, for people who would rather type than click. Real Chromium draws the page, so sites and extensions work as they do anywhere. Next: an AI agent, a ⌘T away in the same bar.")
            .key("lede").font(bp.lede()).color(look.muted).wrap().selectable(true).max_w(MEASURE))
        .child(row().key("actions").flex_wrap().gap(10.0).mt(if bp.phone() { 12.0 } else { 18.0 })
            .child(button("get", "Get the preview", "#download", Button::Primary, look))
            .child(button("tour", "See how it works", "#features", Button::Quiet, look)));
    let (title_col, copy_col, head) = if bp.phone() {
        (title_col.w_full(), copy_col.w_full(), col().gap(8.0))
    } else {
        (title_col.w(0.0).grow(0.92), copy_col.w(0.0).grow(1.08), row().gap(44.0).items_end())
    };
    let words = head.key("hero-text").w_full().child(title_col).child(copy_col);

    // Soft grey showcase stage card with a large soft shadow, framing the floating Air window.
    let stage = col().key("shown").w_full().min_w(0.0)
        .padding(if bp.phone() { 10.0 } else { 22.0 })
        .radius(if bp.phone() { 16.0 } else { 24.0 })
        .fill(look.card)
        .border(1.0, look.wash(0.05))
        .shadow(20.0, 64.0, look.wash(0.08))
        .on_visible(move |s: &mut State, on: bool, _tx: &mut Tx| s.bar.visible(on && autoplay, reduced))
        .child(window(s, cx, look, bp));

    col().key("hero").w_full()
        .pt(if bp.phone() { 8.0 } else { 18.0 })
        .pb(if bp.phone() { 44.0 } else { 72.0 })
        .gap(if bp.phone() { 14.0 } else { 22.0 })
        .child(words)
        .child(stage)
}
