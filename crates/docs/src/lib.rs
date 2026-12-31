//! The docs of Lointain's components, drawn by Rune with those same components: every preview is
//! the component itself, to point at, focus and press. One page in web document mode, as the site
//! is: the browser scrolls real headings, words and links, and `--html` writes the same page out
//! for a browser without WebGPU.
//!
//! What a page says comes from the code: the options from the doc comments in `crates/ui` and the
//! examples' words and code from `examples.rs` (`source.rs` reads both). Only when to use a
//! component is written by hand (`pages.rs`).

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::sync::OnceLock;

use lointain_core::config::Appearance;
use lointain_core::derive::{self, Mode};
use lointain_core::theme::{self, Theme};
use lointain_ui::Look;
use lointain_ui::behaviour::ListKeys;
use lointain_ui::color_picker::Picked;
use lointain_ui::dropdown::OpenMenu;
use lointain_ui::horizontal_list::ListScroll;
use rune::{App, AppSpec, TextEdit, Tx};

mod examples;
mod foundations;
pub mod jump;
mod live_bar;
mod live_pill;
mod live_side;
mod live_wizard;
#[cfg(not(target_arch = "wasm32"))]
mod looks;
mod page;
pub mod pages;
mod parts;
mod play;
pub mod source;
mod web;

#[cfg(test)]
mod behaviour;

/// The page that is open, and what a visitor changed on it.
pub struct Docs {
    /// Its place in `pages::ALL`.
    pub page: usize,
    /// Private Night, which keeps its own colour, instead of Air.
    pub night: bool,
    /// The colour Air takes, as a Space's is in the browser.
    pub colour: Picked,
    /// The menu it is picked in is open, and in it the picker for any other colour.
    pub theme_open: bool,
    pub any_colour: bool,
    /// Document scroll offset when the theme popover opened from the sticky header.
    pub theme_scroll_y: f32,
    /// Air in the light, in the dark, or as the visitor's system is. Private Night has one look.
    pub scheme: Appearance,
    /// The system is dark, as `page::view` last read it.
    pub system_dark: std::cell::Cell<bool>,
    /// The look as it was last kept for the next visit.
    look_kept: Option<(bool, Appearance, String)>,
    /// The long examples showing all their code.
    pub code: BTreeSet<&'static str>,
    /// The example whose code was copied last.
    pub copied: Option<&'static str>,
    pub play: play::Play,
    /// The Mac reduces motion, as `page::view` last read it.
    pub still: std::cell::Cell<bool>,
    pub filter: TextEdit,
    // What the examples set.
    dots: ListScroll,
    marks: ListScroll,
    few: ListScroll,
    known: ListScroll,
    sides: ListScroll,
    swipe: bool,
    /// Whether the titles' serif was brought along.
    serif: bool,
    pdfs: bool,
    side: &'static str,
    light: &'static str,
    glass: &'static str,
    keep: &'static str,
    menu: OpenMenu,
    /// The right-click menu's keys, while it is open.
    tools: Option<ListKeys>,
    space: String,
    browser: String,
    // Each field its own text: two that share one take the keys from each other.
    name: TextEdit,
    first: TextEdit,
    city: TextEdit,
    street: TextEdit,
    note: TextEdit,
    tall_note: TextEdit,
    bad_note: TextEdit,
    fixed_note: TextEdit,
    fixed: TextEdit,
    home: TextEdit,
    bare: TextEdit,
    find: TextEdit,
    hex: TextEdit,
    query: TextEdit,
    filter_space: TextEdit,
    confirm: TextEdit,
    page_name: TextEdit,
    task: TextEdit,
    // And each colour picker its own colour.
    tint: Picked,
    tried: Picked,
    kept: String,
    fixed_tint: Picked,
    any: Picked,
    any_open: bool,
    pick: usize,
    opened: Option<usize>,
    long: bool,
    // How wide the examples of a wizard are drawn, and where two of them are.
    wizard_w: std::cell::Cell<f32>,
    /// What `page::view` took it to be, before they were laid out.
    wizard_guess: std::cell::Cell<f32>,
    step: usize,
    keys_step: usize,
    side_step: usize,
    engine: &'static str,
    keys_done: bool,
}

impl Default for Docs {
    fn default() -> Docs {
        Docs {
            page: pages::at(&web::path()),
            night: web::read_night(),
            colour: Picked::new(&web::read_colour()),
            theme_open: false,
            any_colour: false,
            theme_scroll_y: 0.0,
            scheme: web::read_scheme(),
            system_dark: Default::default(),
            look_kept: None,
            code: BTreeSet::new(),
            copied: None,
            play: play::Play::default(),
            still: Default::default(),
            filter: TextEdit::new(""),
            swipe: true,
            serif: false,
            pdfs: false,
            side: "left",
            light: "light",
            glass: "medium",
            keep: "30",
            menu: OpenMenu::default(),
            tools: None,
            space: "personal".into(),
            browser: "safari".into(),
            name: TextEdit::new(""),
            dots: ListScroll::default(),
            marks: ListScroll::default(),
            few: ListScroll::default(),
            known: ListScroll::default(),
            sides: ListScroll::default(),
            first: TextEdit::new(""),
            city: TextEdit::new(""),
            street: TextEdit::new(""),
            note: TextEdit::new(""),
            tall_note: TextEdit::new(""),
            bad_note: TextEdit::new(""),
            fixed_note: TextEdit::new(""),
            fixed: TextEdit::new(""),
            home: TextEdit::new(""),
            bare: TextEdit::new(""),
            find: TextEdit::new("dolomites"),
            hex: TextEdit::new("#12"),
            query: TextEdit::new("rust"),
            filter_space: TextEdit::new(""),
            confirm: TextEdit::new(""),
            page_name: TextEdit::new(""),
            task: TextEdit::new(""),
            tint: Picked::new("#6E9AE8"),
            tried: Picked::new("#E2A15C"),
            kept: "#8CCB9B".into(),
            fixed_tint: Picked::new("#B9A3E3"),
            any: Picked::new("#8FB3E6"),
            any_open: true,
            pick: 0,
            opened: None,
            long: false,
            wizard_w: Default::default(),
            wizard_guess: Default::default(),
            step: 1,
            keys_step: 0,
            side_step: 0,
            engine: "duck",
            keys_done: false,
        }
    }
}

/// Air in the light and in the dark, and Private Night, parsed once from `air.toml`.
pub(crate) fn theme_for(mode: Mode) -> &'static Theme {
    static THEMES: OnceLock<[Theme; 3]> = OnceLock::new();
    let [light, dark, night] = THEMES.get_or_init(|| {
        let light = Theme::default_theme();
        let night = theme::night(&light);
        [light, Theme::dark_theme(), night]
    });
    match mode {
        Mode::Light => light,
        Mode::Dark => dark,
        Mode::Night => night,
    }
}

/// The look of `mode` with `colour` as the Space's (`Look::new` keeps the last few it made).
fn look_for(mode: Mode, colour: &str) -> Look {
    let t = theme_for(mode);
    Look::new(t, if mode == Mode::Night { t.space_color(0) } else { colour })
}

/// The grounds that take `colour`, for what the page draws without Rune (index.html). Its words and
/// lines are the same in every colour.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn tint(colour: &str) -> String {
    let rule = |selector: &str, mode| {
        let c = theme_for(mode).palette(derive::read(colour)).colors;
        let [frame, page, card, popover] = [c.sidebar, c.background, c.card, c.popover].map(derive::hex);
        format!("{selector}{{--sidebar:{frame};--background:{page};--card:{card};--popover:{popover}}}")
    };
    rule(":root", Mode::Light) + &rule("html.dark", Mode::Dark)
}

impl Docs {
    /// Turns to another page, as it opens.
    fn open(&mut self, page: usize) {
        let page = if page < pages::ALL.len() { page } else { 0 };
        *self = Docs {
            page,
            night: self.night,
            colour: self.colour.clone(),
            scheme: self.scheme,
            system_dark: self.system_dark.clone(),
            look_kept: self.look_kept.take(),
            ..Docs::default()
        };
        self.wear();
    }

    /// Switches to `page` in-app, saving the current scroll position, updating the browser URL and
    /// tab title, and scrolling to top without reloading the page or WebGPU runtime.
    pub(crate) fn navigate(&mut self, page: usize, tx: &mut Tx) {
        let page = if page < pages::ALL.len() { page } else { 0 };
        let changed = self.page != page;
        if changed {
            web::save_scroll();
            self.open(page);
            let dest = format!("{}.html", pages::ALL[page].slug);
            let _ = tx.push_url(&dest);
            web::set_title(&pages::title_for(page));
            web::scroll_top_for(&dest);
        } else {
            web::scroll_top();
        }
    }

    /// Synchronizes state when browser Back/Forward (`popstate`) changes the URL, restoring the
    /// saved scroll position or hash target rather than snapping to top.
    pub(crate) fn sync_url(&mut self, url: &str) {
        let next = pages::at(url);
        if next != self.page {
            self.open(next);
            web::set_title(&pages::title_for(next));
        }
        web::restore_scroll(url);
    }

    /// Turns to the page at this address.
    fn turn_to(&mut self, slug: &str) {
        self.open(pages::at(slug));
    }

    /// Shows all of a long piece of code, or its start again.
    fn unfold(&mut self, name: &'static str) {
        if !self.code.remove(name) {
            self.code.insert(name);
        }
    }

    fn live_bar(&mut self, show: live_bar::Show) {
        self.turn_to("command-bar");
        self.play.bar.show(show);
    }

    fn live_side(&mut self, show: live_side::Show) {
        self.turn_to("sidebar");
        self.play.side_bar.show(show);
    }

    fn live_pill(&mut self, show: live_pill::Show) {
        self.turn_to("agent-pill");
        self.play.pill.show(show);
    }

    fn live_wizard(&mut self, show: live_wizard::Show) {
        self.turn_to("wizard");
        self.play.wizard.show(show);
    }

    /// Remembers the look for the next visit, once it is another. The picker changes the colour by
    /// itself, so this is asked after everything that happens. Snaps the frame instantly so the
    /// WebGPU canvas and sticky DOM header/sidebars switch looks in lockstep with zero tearing.
    fn keep_look(&mut self, tx: &mut Tx) {
        let same = self.look_kept.as_ref().is_some_and(|(night, scheme, colour)| (*night, *scheme, colour.as_str()) == (self.night, self.scheme, self.colour.hex()));
        if !same {
            let had_look = self.look_kept.is_some();
            self.look_kept = Some((self.night, self.scheme, self.colour.hex().to_string()));
            web::write_look(self.night, self.scheme, self.colour.hex());
            self.wear();
            if had_look {
                tx.instant();
            }
        }
    }

    /// The sidebar to use is in the colour picked, as the browser's is.
    fn wear(&mut self) {
        self.play.side_bar.wear(if self.night { theme::DEFAULT_SPACE_COLOR } else { self.colour.hex() });
    }

    /// Which look the page has, from what was picked and what the system is.
    pub(crate) fn mode(&self) -> Mode {
        match self.scheme {
            _ if self.night => Mode::Night,
            Appearance::Dark => Mode::Dark,
            Appearance::System if self.system_dark.get() => Mode::Dark,
            _ => Mode::Light,
        }
    }

    fn look(&self) -> Look {
        look_for(self.mode(), self.colour.hex())
    }
}

/// A scene for each page, by its slug: `--html` writes each one out.
const SCENES: &[(&str, fn(&mut Docs))] = &[
    ("command-bar", |s| s.turn_to("command-bar")),
    ("command-bar-results", |s| s.live_bar(live_bar::Show::Results)),
    ("command-bar-scope", |s| s.live_bar(live_bar::Show::Scope)),
    ("command-bar-destructive", |s| s.live_bar(live_bar::Show::Destructive)),
    ("command-bar-agent", |s| s.live_bar(live_bar::Show::Agent)),
    ("sidebar", |s| s.turn_to("sidebar")),
    ("sidebar-empty", |s| s.live_side(live_side::Show::Empty)),
    ("sidebar-many", |s| s.live_side(live_side::Show::Many)),
    ("sidebar-spaces", |s| s.live_side(live_side::Show::Spaces)),
    ("sidebar-numbers", |s| s.live_side(live_side::Show::Numbers)),
    ("sidebar-keys", |s| s.live_side(live_side::Show::Keys)),
    ("agent-pill", |s| s.turn_to("agent-pill")),
    ("agent-pill-asks", |s| s.live_pill(live_pill::Show::Asks)),
    ("agent-pill-answered", |s| s.live_pill(live_pill::Show::Answered)),
    ("agent-pill-failed", |s| s.live_pill(live_pill::Show::Failed)),
    ("agent-pill-card", |s| s.live_pill(live_pill::Show::Card)),
    ("agent-pill-small", |s| s.live_pill(live_pill::Show::Small)),
    ("agent-pill-two", |s| s.live_pill(live_pill::Show::Two)),
    ("wizard", |s| s.turn_to("wizard")),
    ("wizard-asks", |s| s.live_wizard(live_wizard::Show::Asks)),
    ("wizard-last", |s| s.live_wizard(live_wizard::Show::Last)),
    ("button", |s| s.turn_to("button")),
    ("icon-button", |s| s.turn_to("icon-button")),
    ("window-buttons", |s| s.turn_to("window-buttons")),
    ("switch", |s| s.turn_to("switch")),
    ("checkbox", |s| s.turn_to("checkbox")),
    ("segmented-control", |s| s.turn_to("segmented-control")),
    ("dropdown", |s| s.turn_to("dropdown")),
    ("text-field", |s| s.turn_to("text-field")),
    ("text-area", |s| s.turn_to("text-area")),
    ("color-picker", |s| s.turn_to("color-picker")),
    ("swatch", |s| s.turn_to("swatch")),
    ("card", |s| s.turn_to("card")),
    ("control-row", |s| s.turn_to("control-row")),
    ("divider", |s| s.turn_to("divider")),
    ("empty-state", |s| s.turn_to("empty-state")),
    ("code-block", |s| s.turn_to("code-block")),
    ("popover", |s| s.turn_to("popover")),
    ("menu", |s| s.turn_to("menu")),
    ("right-click-menu", |s| s.turn_to("right-click-menu")),
    ("right-click-menu-open", |s| {
        s.turn_to("right-click-menu");
        s.tools = Some(ListKeys::on(1));
    }),
    ("dialog", |s| s.turn_to("dialog")),
    ("notice", |s| s.turn_to("notice")),
    ("message", |s| s.turn_to("message")),
    ("badge", |s| s.turn_to("badge")),
    ("dot", |s| s.turn_to("dot")),
    ("key-cap", |s| s.turn_to("key-cap")),
    ("tab-row", |s| s.turn_to("tab-row")),
    ("folder", |s| s.turn_to("folder")),
    ("tile", |s| s.turn_to("tile")),
    ("space-dot", |s| s.turn_to("space-dot")),
    ("horizontal-list", |s| s.turn_to("horizontal-list")),
    ("result-row", |s| s.turn_to("result-row")),
    ("horizon", |s| s.turn_to("horizon")),
    ("colour", |s| s.turn_to("colour")),
    ("type", |s| s.turn_to("type")),
    ("shape", |s| s.turn_to("shape")),
    ("icons", |s| s.turn_to("icons")),
    ("dropdown-open", |s| {
        s.turn_to("dropdown");
        s.menu.open("space");
    }),
    ("light", |s| s.scheme = Appearance::Light),
    ("dark", |s| s.scheme = Appearance::Dark),
    ("night", |s| s.night = true),
    ("theme", |s| s.theme_open = true),
    ("theme-any", |s| {
        s.turn_to("sidebar");
        _ = s.colour.set("#BCA0EF");
        (s.theme_open, s.any_colour) = (true, true);
        s.wear();
    }),
    ("code", |s| s.code.extend(examples::ALL.iter().map(|e| e.name).chain([play::NAME]))),
];

/// The titles' serif for a page that is drawn where Georgia is not, such as any browser's canvas.
const TITLES: &[u8] = include_bytes!("../assets/Gelasio-Titles.ttf");

/// Brings the titles' serif along, once, and settles the lists a swipe moved.
fn poll(s: &mut Docs, clock: f64, tx: &mut Tx) -> bool {
    s.keep_look(tx);
    let mut moved = !std::mem::replace(&mut s.serif, true);
    if moved {
        tx.add_static_font(TITLES);
    }
    moved |= s.play.side_bar.dots.rest(clock, tx);
    for list in [&mut s.play.list, &mut s.dots, &mut s.marks, &mut s.known, &mut s.sides] {
        moved |= list.rest(clock, tx);
    }
    moved
}

pub fn app() -> App<Docs> {
    let title = pages::title_for(pages::at(&web::path()));
    // The fixed-width face Rune brings along, by name: a browser has no other for code.
    let families = ("Inter", if cfg!(target_arch = "wasm32") { "IBM Plex Mono" } else { "ui-monospace" });
    App::new(AppSpec { scenes: SCENES, families, poll: Some(poll), ..AppSpec::new(title, (1200.0, 900.0), Docs::default, page::view) })
        .web_document()
        .on_url_change(|s, url, _| s.sync_url(url))
}

/// Extracts inline SVG strings for every `stroke!` icon in `crates/ui/src/icons.rs`
/// so static HTML exports of `icons.html` render crisp stroke glyphs even without WebGPU.
#[cfg(not(target_arch = "wasm32"))]
fn icon_svgs() -> std::collections::HashMap<String, String> {
    let src = include_str!("../../ui/src/icons.rs");
    let mut map = std::collections::HashMap::new();
    for line in src.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("stroke!(") else { continue };
        let Some((name, after_name)) = rest.split_once(',') else { continue };
        let Some((_, after_raw)) = after_name.split_once("r#\"") else { continue };
        let Some((paths, width)) = after_raw.rsplit_once("\"#") else { continue };
        // What follows the paths is `);`, or `, "1.45");` for a weight of its own.
        let sw = width.split('"').nth(1).unwrap_or("1.7");
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="{sw}" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{paths}</svg>"#
        );
        map.insert(name.trim().to_string(), svg);
    }
    // The wizard's two arrows are its own.
    for name in ["ARROW_LEFT", "ARROW_RIGHT"] {
        let (_, own) = include_str!("../../ui/src/wizard.rs").split_once(&format!("static {name}: ")).expect("the wizard has its arrows");
        let svg = own.split("r##\"").nth(1).and_then(|s| s.split("\"##").next()).expect("each is a drawing");
        map.insert(name.into(), svg.replacen("<svg ", r#"<svg width="20" height="20" aria-hidden="true" "#, 1));
    }
    map
}

#[cfg(not(target_arch = "wasm32"))]
fn svg_at(svg_20: &str, px: u32) -> String {
    if px == 20 {
        svg_20.to_string()
    } else {
        svg_20.replace(r#"width="20" height="20""#, &format!(r#"width="{px}" height="{px}""#))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn inject_static_icons(slug: &str, html: &str) -> String {
    let svgs = icon_svgs();
    let bar = matches!(slug, "command-bar" | "result-row");
    let mut out = String::with_capacity(html.len() + 8192);
    let mut rest = html;
    let needle = "aria-label=\"";
    while let Some(pos) = rest.find(needle) {
        let after_needle = pos + needle.len();
        let Some(end_label) = rest[after_needle..].find('"') else {
            out.push_str(rest);
            return out;
        };
        let label = &rest[after_needle..after_needle + end_label];
        let after_attr = after_needle + end_label + 1;
        let icon_spec: Option<(&str, u32)> = if let Some(name) = label.strip_prefix("Copy icons::") {
            Some((name, 20))
        } else if label.contains(": ") && !label.starts_with("Copy ") && !label.starts_with("Your agent") {
            // Dropdown triggers draw `CHEVRON_DOWN` at 12px (`crates/ui/src/dropdown.rs`).
            Some(("CHEVRON_DOWN", 12))
        } else if bar && let Some(name) = bar_icon(label) {
            Some((name, 16))
        } else {
            match label {
                "Make it small" => Some(("MINUS", 16)),
                "Send message" => Some(("ARROW_UP", 16)),
                "Stop agent" => Some(("STOP_SQUARE", 16)),
                "Copy answer" => Some(("COPY", 16)),
                "Close and let its folder go" => Some(("CLOSE", 16)),
                "Reload" => Some(("RELOAD", 16)),
                "Back" if slug == "wizard" => Some(("ARROW_LEFT", 15)),
                "Back" => Some(("BACK", 16)),
                "Settings" => Some(("SETTINGS", 16)),
                "Save name" => Some(("CHECK", 16)),
                "Find in page" => Some(("SEARCH", 16)),
                "Clear search" => Some(("CLOSE", 14)),
                "Delete" | "Remove from history" => Some(("TRASH", 16)),
                "Copy link" => Some(("LINK", 15)),
                "Open page" => Some(("GLOBE", 15)),
                // A code block's, which is an icon alone: the agent's pill has one that is a word.
                "Copy" | "Copy config.toml" | "Copy tabs.rs" if !rest[after_attr..].starts_with("><p") => Some(("COPY", 16)),
                "Close tab" => Some(("CLOSE", 15)),
                "Move to Space" => Some(("MOVE_SPACE", 15)),
                "Light" => Some(("SUN", 15)),
                "Dark" => Some(("MOON", 15)),
                "System" => Some(("MONITOR", 15)),
                "Split" | "Split with" => Some(("SPLIT", 15)),
                "Keep" => Some(("BOOKMARK", 15)),
                "Site access" => Some(("CHEVRON_RIGHT", 14)),
                _ => None,
            }
        };
        if let Some((name, px)) = icon_spec
            && let Some(svg) = svgs.get(name)
            && let Some(empty_div) = rest[after_attr..].find("></div>")
            && empty_div < 140
        {
            let insert_at = after_attr + empty_div + 1;
            out.push_str(&rest[..insert_at]);
            out.push_str(&svg_at(svg, px));
            rest = &rest[insert_at..];
            continue;
        }
        out.push_str(&rest[..after_attr]);
        rest = &rest[after_attr..];
    }
    out.push_str(rest);
    out
}

/// The icon of what the Command bar and Result row pages show, by its label.
#[cfg(not(target_arch = "wasm32"))]
fn bar_icon(label: &str) -> Option<&'static str> {
    Some(match label {
        "The Rust Programming Language" | "Rust async book" | "Hacker News" | "Tide" | "Tre Cime huts" => "GLOBE",
        "rust" | "zoom" | "rust async" | "rust async book" => "SEARCH",
        "Zoom Earth" => "HISTORY",
        "Zoom in" => "ZOOM_IN",
        "Zoom out" => "ZOOM_OUT",
        "Switch to Italy trip" => "CHEVRON_RIGHT",
        "Rename" => "PENCIL",
        "Cancel" => "BACK",
        "Back" => "BACKSPACE",
        "Pin" => "PIN",
        "Ask your agent" => "SPARK",
        "Let go of Italy trip" => "ARCHIVE",
        "Medium transparency" | "High transparency" => "PALETTE",
        "Reset all settings to defaults" | "Scope: Reset settings" | "Delete this Space" => "TRASH",
        _ => return None,
    })
}

/// Fills in what the HTML of a still bar leaves empty: the text of its field, the icon before it,
/// and the sign on the Return key.
#[cfg(not(target_arch = "wasm32"))]
fn still_bars(html: &str) -> String {
    const FIELD: &str = r#"<div class="FIELD" aria-hidden="true"></div></div>"#;
    let svgs = icon_svgs();
    // The fields of the page, from the top: the live one, then the examples'. (Words, typed.)
    let mut fields = [("Search or open a tab", false), ("rust", true), ("Up, down, then Return", false), ("Find a page", false), ("Return resets", false)].into_iter();
    let (mut out, mut rest) = (String::with_capacity(html.len() + 4096), html);
    let tail = FIELD.split("FIELD").nth(1).expect("the text has a gap");
    while let Some(at) = rest.find(tail) {
        // `<div class="lead"></div><div class="slot"><div class="…" aria-hidden="true"></div></div>`
        let opening = rest[..at].rfind("<div class=\"").expect("the class is in a tag");
        let slot = rest[..opening].rfind("<div class=\"").expect("the field is in its slot");
        // Anything else hidden from a screen reader, such as a line, has something before it.
        if rest[slot..opening].matches('<').count() != 1 {
            out.push_str(&rest[..at + tail.len()]);
            rest = &rest[at + tail.len()..];
            continue;
        }
        let (words, typed) = fields.next().expect("a field of the Command bar page has no words here: add them to `still_bars`");
        match rest[..slot].strip_suffix("></div>") {
            Some(lead) => {
                out.push_str(lead);
                out.push('>');
                out.push_str(&svg_at(&svgs["SEARCH"], 20));
                out.push_str("</div>");
            }
            None => out.push_str(&rest[..slot]),
        }
        out.push_str(&rest[slot..opening]);
        let (size, faint) = (if typed || ["Search", "Up,"].iter().any(|w| words.starts_with(w)) { 19 } else { 15 }, if typed { "" } else { ";opacity:.75" });
        out.push_str(&format!(r#"<p style="margin:0;width:100%;font:450 {size}px/58px var(--rune-sans);white-space:nowrap;overflow:hidden;text-overflow:ellipsis{faint}">{words}</p></div>"#));
        rest = &rest[at + tail.len()..];
    }
    out.push_str(rest);
    assert!(fields.next().is_none(), "the Command bar page has fewer fields than `still_bars` has words");
    out
}

/// The words in the empty field of the Agent pill page's card, which the HTML leaves out.
#[cfg(not(target_arch = "wasm32"))]
fn still_card(html: &str) -> String {
    const EMPTY: &str = "\" aria-hidden=\"true\"></div>";
    let at = html.match_indices(EMPTY).map(|(i, _)| i).find(|i| {
        let class = html[..*i].rsplit("<div class=\"").next().unwrap_or_default();
        html.contains(&format!(".{class}{{flex-grow:1;flex-basis:0;height:30px;"))
    });
    let at = at.expect("the card's field is on the page") + EMPTY.len() - "</div>".len();
    let t = Theme::default_theme();
    let l = Look::new(&t, t.space_color(theme::DEFAULT_SPACE_HUE));
    let words = lointain_ui::agent_pill::AgentCard::new(&l, lointain_core::agent_pill::Phase::Works, 440.0).prompt();
    let words = format!(r#"<p style="margin:0;font:450 14px/30px var(--rune-sans);white-space:nowrap;overflow:hidden;opacity:.75">{words}</p>"#);
    format!("{}{words}{}", &html[..at], &html[at..])
}

/// The icons of the pages made of small pieces that have no name to a screen reader, from the top.
#[cfg(not(target_arch = "wasm32"))]
fn quiet_icons(slug: &str) -> Vec<&'static str> {
    const GLOBE: &str = "GLOBE";
    match slug {
        "sidebar" => [
            // The live one: its toolbar, address, tiles, kept tab, folder, tabs and foot.
            &["SIDEBAR", "FORWARD", "LOCK", GLOBE, GLOBE, GLOBE, GLOBE, "PLUS", "FOLDER_OPEN", GLOBE, GLOBE, GLOBE, GLOBE, GLOBE, "CLOSE", "PLUS"][..],
            // Usage, then the addresses.
            &["LOCK", "PLUS", GLOBE, GLOBE],
            &["LOCK", "SEARCH"],
        ]
        .concat(),
        "agent-pill" => [
            // The live one: only the pill.
            &["SPARK", "CHEVRON_UP"][..],
            // Usage, a question, an answer and its field, then the card.
            &["SPARK", "CHEVRON_UP", "SPARK", "CHECK", "CLOSE", "SPARK", "SPARK"],
            // A question made small, and with several agents.
            &["SPARK", "CHEVRON_UP", "SPARK"],
        ]
        .concat(),
        "tab-row" => [
            // Usage, the states, then a kept tab, and one that wandered off.
            &[GLOBE, "CLOSE", GLOBE, GLOBE, GLOBE, GLOBE, "MINUS", GLOBE, "RETURN_ORIGIN", "MINUS"][..],
            // With ⌘ held, asleep, and the one to try, whose close button has a name.
            &[GLOBE; 3],
        ]
        .concat(),
        "folder" => [
            // Usage, one open with its tabs, and one closed.
            &["FOLDER_CLOSED", "FOLDER_OPEN", GLOBE, GLOBE, "FOLDER_CLOSED"][..],
            // Empty, with its menu, then the one to try.
            &["FOLDER_OPEN", "MORE_HORIZONTAL", "FOLDER_CLOSED"],
        ]
        .concat(),
        "tile" => vec![GLOBE; 7],
        // Two settings, what is set now, then a row of the shelf and its bin.
        "result-row" => vec!["SETTINGS", "SETTINGS", "CHECK", "ARCHIVE", "TRASH"],
        "key-cap" => vec!["RETURN"; 2],
        // Continue: the live one, usage, and the two examples.
        "wizard" => vec!["ARROW_RIGHT"; 4],
        _ => vec![],
    }
}

/// Draws `quiet_icons` where the HTML left them out: an empty square of nothing but a size.
#[cfg(not(target_arch = "wasm32"))]
fn still_icons(slug: &str, html: &str) -> String {
    let names = quiet_icons(slug);
    if names.is_empty() {
        return html.to_string();
    }
    let svgs = icon_svgs();
    let square = |class: &str| {
        let rule = html.split(&format!(".{class}{{")).nth(1)?.split('}').next()?;
        let mut sides = rule.strip_prefix("flex-shrink:0;")?.split(';');
        let (w, h) = (sides.next()?.strip_prefix("width:")?, sides.next()?.strip_prefix("height:")?);
        (w == h && sides.all(|s| s.starts_with("opacity:") || s == "display:flex")).then_some(())
    };
    let (mut out, mut rest, mut left) = (String::with_capacity(html.len() + 8192), html, names.iter());
    while let Some(at) = rest.find("\"></div>") {
        let class = rest[..at].rsplit("<div class=\"").next().unwrap_or_default();
        out.push_str(&rest[..at + 2]);
        // What a phone leaves out has a second class, for the widths that have it.
        let own = class.rsplit(' ').next().unwrap_or_default();
        if !class.contains(['"', '<']) && square(own).is_some() {
            let name = left.next().unwrap_or_else(|| panic!("the {slug} page has more icons than `quiet_icons` names"));
            // One after a button's words has their ink. The others are quiet, as the live ones are.
            let look = if *name == "ARROW_RIGHT" { words_ink(html, &rest[..at]) } else { r#"style="opacity:.72""#.into() };
            out.push_str(&svgs[*name].replace(r#"width="20" height="20""#, &format!(r#"width="100%" height="100%" {look}"#)));
        }
        rest = &rest[at + 2..];
    }
    out.push_str(rest);
    assert_eq!(left.count(), 0, "the {slug} page has fewer icons than `quiet_icons` names");
    out
}

/// The colour of the words just before an icon, as attributes for it: their own class holds it for the
/// light, and the one the looks share (`looks.rs`) for the others.
#[cfg(not(target_arch = "wasm32"))]
fn words_ink(html: &str, before: &str) -> String {
    let class = before.rsplit("<p class=\"").next().and_then(|p| p.split('"').next()).expect("words before the icon");
    let own = class.rsplit(' ').next().unwrap_or_default();
    let ink = html.split(&format!(".{own}{{")).nth(1).and_then(|r| r.split('}').next()).and_then(|r| r.split(';').find(|s| s.starts_with("color:"))).expect("the words have a colour");
    format!(r#"class="{}" style="{ink}""#, class.split(' ').next().unwrap_or_default())
}

/// `↵` at the end of a key cap as a drawing, for the same reason as `draw_return_as_icon`.
#[cfg(not(target_arch = "wasm32"))]
fn return_keys(html: &str) -> String {
    let svg = svg_at(&icon_svgs()["RETURN"], 12).replace("<svg ", r#"<svg style="vertical-align:-2px" "#);
    html.replace("↵</p>", &format!("{svg}</p>"))
}

/// The Return key's sign, in the empty cap at the end of a selected row.
#[cfg(not(target_arch = "wasm32"))]
fn return_signs(html: &str) -> String {
    let svg = svg_at(&icon_svgs()["RETURN"], 12);
    let (mut out, mut rest) = (String::with_capacity(html.len() + 4096), html);
    while let Some(at) = rest.find("></div></div>") {
        // `<p …>Switch</p><div class="…"><div class="…"></div></div></div>`, and on a phone, where
        // the word is left out, the same two at the start of their row.
        let (cap, after) = (rest[..at].rmatch_indices('<').nth(1).map_or(at, |(i, _)| i), &rest[at + "></div></div>".len()..]);
        let empty = rest[cap..at].matches("<div class=\"").count() == 2;
        let ends_its_row = rest[..cap].ends_with("</p>") && after.starts_with("</div>");
        out.push_str(&rest[..at + 1]);
        if empty && (ends_its_row || after.starts_with("<p ")) {
            out.push_str(&svg);
        }
        rest = &rest[at + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(not(target_arch = "wasm32"))]
fn export_all_html(out_dir: &str, template_path: &str) {
    let out = std::path::Path::new(out_dir);
    std::fs::create_dir_all(out).expect("create docs output dir");
    let template_src = std::fs::read_to_string(template_path).expect("read docs html template");
    // A class on <html> says which look the page has.
    let template_src = template_src.replace("__THEME__", &theme::CSS.replace(".theme-night", "html.night").replace(".theme-dark", "html.dark"));
    let tmp_dir = std::env::temp_dir().join(format!("lointain-docs-{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");

    // Pre-warm shared source & theme caches once before parallel threads start.
    let _ = theme_for(Mode::Light);
    let templates = tmp_dir.join("templates");
    std::fs::create_dir_all(&templates).expect("create temp dir");
    for p in pages::ALL {
        std::fs::write(templates.join(format!("{}.html", p.slug)), template_src.replace("__TITLE__", p.title)).expect("write temp template");
    }
    let drawn = [("light", Mode::Light), ("dark", Mode::Dark), ("night", Mode::Night)].map(|(name, mode)| {
        let dir = tmp_dir.join(name);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        web::set_static_export(Some(mode));
        export_look(&dir, &templates);
        dir
    });
    web::set_static_export(None);
    for p in pages::ALL {
        let file = format!("{}.html", p.slug);
        let [light, dark, night] = drawn.each_ref().map(|dir| std::fs::read_to_string(dir.join(&file)).expect("the page is drawn"));
        std::fs::write(out.join(&file), looks::merge(p.slug, &light, &[("dark", dark), ("night", night)])).expect("write the page");
    }

    if let Some(first) = pages::ALL.first() {
        std::fs::copy(out.join(format!("{}.html", first.slug)), out.join("index.html")).expect("copy index.html");
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

/// Every page as HTML, in the look `web::set_static_export` was told.
#[cfg(not(target_arch = "wasm32"))]
fn export_look(out: &std::path::Path, templates: &std::path::Path) {

    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(pages::ALL.len()).min(8);
    let chunk = pages::ALL.len().div_ceil(workers);
    std::thread::scope(|scope| {
        for slice in pages::ALL.chunks(chunk) {
            scope.spawn(move || {
                for p in slice {
                    let tpl = templates.join(format!("{}.html", p.slug));
                    let dest = out.join(format!("{}.html", p.slug));
                    app()
                        .args([
                            "lointain-docs".into(),
                            "--scene".into(),
                            p.slug.into(),
                            "--html".into(),
                            dest.to_string_lossy().into_owned(),
                            "--html-widths".into(),
                            "320,390,640,900,1180,1280".into(),
                            "--html-template".into(),
                            tpl.to_string_lossy().into_owned(),
                        ])
                        .run();
                    if let Ok(raw) = std::fs::read_to_string(&dest) {
                        let mut html = return_keys(&inject_static_icons(p.slug, &raw));
                        // Before `still_icons`, which would count the signs too.
                        if p.slug == "result-row" {
                            html = return_signs(&html);
                        }
                        html = still_icons(p.slug, &html);
                        if p.slug == "command-bar" {
                            html = return_signs(&still_bars(&html));
                        }
                        if p.slug == "agent-pill" {
                            html = still_card(&html);
                        }
                        let _ = std::fs::write(&dest, html);
                    }
                }
            });
        }
    });
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen(start))]
pub fn start() {
    #[cfg(target_arch = "wasm32")]
    {
        lointain_ui::bar::draw_return_as_icon();
        if let Err(error) = app().try_run() {
            log_error(&error.to_string());
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let args: Vec<String> = std::env::args().collect();
        if let Some(i) = args.iter().position(|a| a == "--html-all")
            && let (Some(out_dir), Some(template_path)) = (args.get(i + 1), args.get(i + 2))
        {
            export_all_html(out_dir, template_path);
            return;
        }
        if args.iter().any(|a| a == "--html") {
            web::set_static_export(Some(Mode::Light));
        }
        app().run();
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn log_error(message: &str);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    fn press(rt: &mut Runtime<Docs>, key: Key) {
        rt.key(KeyEvent { key, mods: Mods::default() });
        rt.frame(1.0);
        rt.frame(1.0);
    }

    #[test]
    fn every_page_has_its_scene_options_and_examples() {
        for (i, p) in pages::ALL.iter().enumerate() {
            let mut s = Docs::default();
            SCENES.iter().find(|c| c.0 == p.slug).unwrap_or_else(|| panic!("no scene for {}", p.slug)).1(&mut s);
            assert_eq!(s.page, i, "{}", p.slug);
            assert_eq!(pages::at(&format!("/docs/{}.html", p.slug)), i);
            assert_eq!(pages::at(&format!("/{}", p.slug)), i);
            assert_eq!(p.sections.is_none(), examples::ALL.iter().any(|e| e.name.starts_with(p.prefix)), "{} has examples", p.slug);
            for (name, about) in source::pieces(p.pieces) {
                assert!(!about.is_empty(), "{name} has no doc comment");
            }
            // The rules of crates/docs/AGENTS.md: a preview on every page about a component, and one
            // that really works on every page about a component put together from others.
            assert!(p.sections.is_some() || p.play.is_some() || p.live.is_some(), "{} has a preview to try: give its Page a `play`, or a `live`", p.slug);
            assert!(p.group != "Full examples" || p.live.is_some(), "{} is put together from other components: give its Page a `live` one, with its states and keys", p.slug);
            assert!(p.sections.is_some() || !p.when.is_empty(), "{} says when to use it", p.slug);
            if p.item.is_empty() {
                assert!(p.sections.is_some() || !p.pieces.is_empty(), "{} says what it is made of", p.slug);
                continue;
            }
            for (name, about) in source::parts(p.item).into_iter().chain(source::parts(p.filled_by)) {
                assert!(!about.is_empty(), "{}: the part {name} has no doc comment", p.slug);
            }
            for o in source::options(p.item) {
                assert!(!o.about.is_empty(), "{}::{} has no doc comment", p.item, o.name);
            }
        }
    }

    /// What a file of `crates/ui` lets others draw: the types with a public method that gives an
    /// `El`, and the public functions that give one.
    fn drawn_in(src: &str) -> (Vec<String>, Vec<String>) {
        let word = |s: &str| s.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<String>();
        let (mut types, mut functions, mut of) = (Vec::new(), Vec::new(), None);
        let mut lines = src.lines();
        while let Some(line) = lines.next() {
            if let Some(rest) = line.strip_prefix("impl") {
                // Past `<'a, S: 'static>`, to the type's own name.
                let mut depth = 0;
                let name = rest.trim_start_matches(|c| {
                    depth += i32::from(c == '<') - i32::from(c == '>');
                    depth > 0 || c == '>' || c == ' '
                });
                of = Some(word(name));
            } else if line.starts_with('}') {
                of = None;
            }
            let Some(rest) = line.trim_start().strip_prefix("pub fn ") else { continue };
            // A long signature goes on over the next lines.
            let mut signature = line.to_string();
            while !signature.ends_with('{') && !signature.ends_with('}') {
                let Some(next) = lines.next() else { break };
                signature.push_str(next);
            }
            if !signature.contains(") -> El {") {
                continue;
            }
            match &of {
                Some(t) if !types.contains(t) => types.push(t.clone()),
                None if !line.starts_with(' ') => functions.push(word(rest)),
                _ => {}
            }
        }
        (types, functions)
    }

    fn ui_files(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            if path.is_dir() {
                // A behaviour has no look: the components made with it are documented.
                if !path.ends_with("behaviour") {
                    ui_files(&path, found);
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
    }

    /// crates/ui/AGENTS.md: a new shared component comes with its page, in the same change. The
    /// files are read from the folder, so a new one joins by itself.
    #[test]
    fn every_component_in_the_code_has_its_docs() {
        let mut files = Vec::new();
        ui_files(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src"), &mut files);
        files.sort();
        let shown = include_str!("examples.rs");
        let pieces: Vec<&str> = pages::ALL.iter().flat_map(|p| source::pieces(p.pieces)).map(|(name, _)| name.as_str()).collect();
        let (mut seen, mut missing) = (0, Vec::new());
        for path in files {
            let file = path.file_stem().unwrap().to_str().unwrap();
            let (types, functions) = drawn_in(&std::fs::read_to_string(&path).unwrap());
            seen += types.len() + functions.len();
            missing.extend(types.iter().filter(|t| !pages::ALL.iter().any(|p| [p.item, p.filled_by].contains(&t.as_str()))).map(|t| format!("{file}::{t}: add a Page with `item: \"{t}\"`")));
            missing.extend(functions.iter().map(|f| format!("{file}::{f}")).filter(|f| !pieces.contains(&f.as_str()) && !shown.contains(&format!("{f}("))).map(|f| format!("{f}: list it in the `pieces` of a Page, or use it in an example")));
        }
        assert!(seen > 30, "the components are found in crates/ui: {seen}");
        assert!(
            missing.is_empty(),
            "in crates/ui but not in the component docs (crates/docs/src/pages.rs; its examples go in examples.rs, its controls in play.rs, a new file in source.rs):\n  {}",
            missing.join("\n  ")
        );
    }

    #[test]
    fn a_new_component_is_seen_however_it_is_written() {
        let src = "impl<'a, S: 'static> Slider<'a, S> {\n    pub fn new() -> Self {\n    }\n    pub fn view(self) -> El {\n    }\n}\nimpl Plain {\n    pub fn face(\n        self,\n    ) -> El {\n    }\n}\nimpl Quiet {\n    pub fn mark(self, draw: impl Fn() -> El) -> Self {\n    }\n    fn own(self) -> El {\n    }\n}\npub fn rule(\n    l: &Look,\n) -> El {\n}\npub fn ink(l: &Look) -> Color {\n}\nfn own() -> El {\n}\n";
        assert_eq!(drawn_in(src), (vec!["Slider".to_string(), "Plain".into()], vec!["rule".to_string()]));
    }

    #[test]
    fn only_a_copy_button_without_words_gets_the_icon() {
        let word = r#"<div class="a" aria-label="Copy"><p class="t">Copy</p></div><div class="b"></div>"#;
        assert_eq!(inject_static_icons("agent-pill", word), word);
        assert!(inject_static_icons("code-block", r#"<div class="a" aria-label="Copy"><div class="b"></div></div>"#).contains("<svg"));
    }

    #[test]
    fn the_options_are_what_the_code_says() {
        let find = |item: &'static str, name: &str| source::options(item).iter().find(|o| o.name == name).unwrap_or_else(|| panic!("no {name}"));
        let v = find("Button", "variant");
        assert_eq!((v.choices.as_str(), v.default.as_str()), ("Primary, Secondary, Quiet", "Secondary"));
        assert!(v.about.ends_with("Shorter: `primary`, `primary_if`, `quiet`."), "{}", v.about);
        assert_eq!(find("IconButton", "variant").default, "Quiet", "each component has its own default");
        assert_eq!(find("Button", "size").default, "Medium");
        assert_eq!(find("Button", "danger").choices, "on, off");
        assert_eq!((find("TabRow", "open").default.as_str(), find("TabRow", "kept").default.as_str()), ("on", "off"));
        assert_eq!((source::last("Button"), source::last("Segmented"), source::last("Field")), ("press", "pick", "edit"));
        assert_eq!(find("Dropdown", "placeholder").default, "“Choose…”");
        assert_eq!(find("Field", "on_enter").choices, "what to run");
        assert_eq!((find("Dialog", "width").choices.as_str(), find("Dialog", "width").default.as_str()), ("points", "398"));
        assert_eq!((source::last("MenuItem"), source::last("Dialog"), source::last("Badge")), ("press", "over", "view"));
    }

    #[test]
    fn cached_source_matches_uncached_parsing() {
        for p in pages::ALL {
            if !p.item.is_empty() {
                assert_eq!(source::options(p.item), source::parse_options(p.item).as_slice(), "options cache {}", p.item);
                assert_eq!(source::last(p.item), source::parse_last(p.item), "last cache {}", p.item);
            }
            if !p.pieces.is_empty() {
                assert_eq!(source::pieces(p.pieces), source::parse_pieces(p.pieces).as_slice(), "pieces cache {}", p.slug);
            }
        }
        for e in examples::ALL {
            assert_eq!(source::code(e.name), source::parse_code(e.name), "code cache {}", e.name);
        }
    }

    #[test]
    fn client_navigation_updates_url_and_handles_popstate() {
        let mut rt = app().headless_runtime((1200.0, 3000.0), Env::new(false, 1.0));
        rt.set_current_url(Some("https://lointain-components.pages.dev/button.html"));
        rt.frame(1.0);
        rt.click("nav-dropdown");
        rt.frame(1.0);
        assert_eq!(pages::ALL[rt.state.page].slug, "dropdown");
        assert_eq!(rt.current_url(), Some("https://lointain-components.pages.dev/dropdown.html"));
        // Same-page hash change keeps current page & interactive state intact.
        rt.state.play.presses = 3;
        rt.notify_url_change("https://lointain-components.pages.dev/dropdown.html#try");
        assert_eq!(pages::ALL[rt.state.page].slug, "dropdown");
        assert_eq!(rt.state.play.presses, 3);
        // Back navigation via popstate restores the earlier page.
        rt.notify_popstate("https://lointain-components.pages.dev/switch.html");
        assert_eq!(pages::ALL[rt.state.page].slug, "switch");
        // Unknown or root paths fall back cleanly to page 0.
        rt.notify_popstate("https://lointain-components.pages.dev/does-not-exist.html?foo=1#bar");
        assert_eq!(rt.state.page, 0);
    }

    #[test]
    fn every_example_has_its_words_code_and_page() {
        for e in examples::ALL {
            assert!(source::code(e.name).contains("(l"), "{}: its code is found", e.name);
            let paired = pages::ALL.iter().any(|p| p.pairs.iter().flatten().any(|x| x.0 == e.name));
            let own = pages::ALL.iter().any(|p| e.name.starts_with(p.prefix));
            let plain = pages::ALL.iter().any(|p| p.plain == e.name);
            assert!(paired || own || plain, "{} is on no page", e.name);
            assert!(paired || plain || !e.about().is_empty(), "{} says nothing under its title", e.name);
        }
    }

    #[test]
    fn the_words_have_their_column_at_every_width() {
        for (w, at_least) in [(320.0, 280.0), (390.0, 350.0), (640.0, 590.0), (760.0, 700.0), (900.0, 600.0), (1000.0, 700.0), (1200.0, 780.0), (1600.0, 1180.0), (2560.0, 2140.0)] {
            let mut rt = app().headless_runtime((w, 3000.0), Env::new(false, 1.0));
            rt.state.turn_to("button");
            rt.frame(1.0);
            rt.frame(1.0);
            let [x, _, width, _] = rt.presented("button-page").unwrap().0;
            assert!(width >= at_least && x + width <= w, "{w}: {width} wide at {x}");
            if w >= 1180.0 {
                let [left, _, _, _] = rt.presented("components").unwrap().0;
                let [right, _, menu, _] = rt.presented("contents").unwrap().0;
                assert!(left <= 24.0 && (0.0..=24.0).contains(&(w - right - menu)), "{w}: menus at {left} and {}", right + menu);
            }
            for key in ["theme", "scheme-dark"] {
                let [x, _, width, _] = rt.presented(key).unwrap().0;
                assert!(x >= 16.0 && x + width <= w - 16.0, "{w}: {key} is from {x} to {}", x + width);
            }
        }
    }

    /// The colour and the mode: every pick on a light and on a dark system, kept from page to page.
    #[test]
    fn the_look_follows_the_colour_the_mode_and_the_system() {
        for system in [false, true] {
            let mut rt = app().headless_runtime((1200.0, 3000.0), Env::new(system, 1.0));
            rt.frame(1.0);
            let click = |rt: &mut Runtime<Docs>, key: &str| {
                rt.click(key);
                rt.frame(1.0);
                rt.frame(1.0);
            };
            let ground = |rt: &Runtime<Docs>| rt.elements().into_iter().find(|e| e.key.as_deref() == Some("page")).unwrap().fill;
            let of = |mode, colour: &str| look_for(mode, colour).sidebar;
            let air = |dark| if dark { Mode::Dark } else { Mode::Light };
            let (grey, blue) = (theme::DEFAULT_SPACE_COLOR, theme_for(Mode::Light).space_color(0).to_string());
            assert_eq!(rt.state.scheme, Appearance::System, "a first visit follows the system");
            for (scheme, dark) in [("system", system), ("dark", true), ("light", false), ("system", system), ("dark", true)] {
                click(&mut rt, &format!("scheme-{scheme}"));
                assert_eq!(rt.state.scheme.id(), scheme);
                assert_eq!(ground(&rt), of(air(dark), grey), "Air, {scheme}, on a system that is dark: {system}");
            }
            click(&mut rt, "theme");
            click(&mut rt, "theme-Blue");
            assert_eq!(ground(&rt), of(Mode::Dark, &blue), "a colour of the palette");
            assert_ne!(ground(&rt), of(Mode::Dark, grey));
            click(&mut rt, "theme-any");
            assert_eq!(ground(&rt), of(Mode::Dark, &blue), "the picker starts from the colour there is");
            rt.click("theme-colour-hue");
            rt.frame(1.0);
            let own = rt.state.colour.hex().to_string();
            assert_ne!(own, blue, "the slider went to the middle");
            assert_eq!(ground(&rt), of(Mode::Dark, &own), "any other shows as it is picked");
            click(&mut rt, "theme-private");
            assert_eq!(ground(&rt), of(Mode::Night, grey), "Private Night has its own");
            assert!(rt.presented("theme-colour-hue").is_none(), "with nothing to pick");
            press(&mut rt, Key::Escape);
            assert!(!rt.state.theme_open, "Escape closes the menu");
            click(&mut rt, "scheme-light");
            assert_eq!((rt.state.scheme, ground(&rt)), (Appearance::Dark, of(Mode::Night, grey)), "Private Night has one look, so its mode can't be changed");
            click(&mut rt, "theme");
            click(&mut rt, "theme-private");
            assert_eq!(ground(&rt), of(Mode::Dark, &own), "Air comes back as it was");
            click(&mut rt, "theme-private");
            click(&mut rt, "theme-Pink");
            assert!(!rt.state.night, "a colour picked in Private Night leads out of it");
            press(&mut rt, Key::Escape);
            let pink = rt.state.colour.hex().to_string();
            click(&mut rt, "nav-sidebar");
            assert_eq!(ground(&rt), of(Mode::Dark, &pink), "another page keeps it");
            assert_eq!(at(&rt, "side-window").fill, of(Mode::Dark, &pink), "and so has the sidebar on it");
            click(&mut rt, "scheme-system");
            rt.set_system_dark(!system);
            rt.frame(1.0);
            rt.frame(1.0);
            assert_eq!(ground(&rt), of(air(!system), &pink), "the system changed while the page is open");
        }
    }

    fn at(rt: &Runtime<Docs>, key: &str) -> rune::ElementInfo {
        rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} does not show"))
    }

    /// The page's own HTML is in a grey until a colour is picked, so theirs must be the same.
    #[test]
    fn the_tint_of_the_first_colour_is_the_look_the_html_has() {
        for rule in tint(theme::DEFAULT_SPACE_COLOR).to_ascii_lowercase().split(['{', ';', '}']).filter(|r| r.starts_with("--")) {
            assert!(theme::CSS.contains(&rule.replace(':', ": ")), "{rule}");
        }
        assert_ne!(tint("#8FB3E6"), tint(theme::DEFAULT_SPACE_COLOR));
    }

    #[test]
    fn the_inputs_work_on_their_own_pages() {
        let mut rt = app().headless_runtime((1200.0, 3000.0), Env::new(false, 1.0));
        rt.frame(1.0);
        rt.click("nav-segmented-control");
        rt.frame(1.0);
        assert_eq!(pages::ALL[rt.state.page].slug, "segmented-control");
        rt.click("side-right");
        assert_eq!(rt.state.side, "right");
        rt.click("side-off-left");
        assert_eq!(rt.state.side, "right", "a disabled control does nothing");
        rt.click("nav-switch");
        rt.frame(1.0);
        assert_eq!(rt.state.side, "left", "a page opens as it was");
    }

    #[test]
    fn sidebar_filter_clears_on_escape() {
        let mut rt = app().headless_runtime((1200.0, 3000.0), Env::new(false, 1.0));
        rt.frame(1.0);
        rt.click("nav-filter");
        rt.frame(1.0);
        "drop".chars().for_each(|c| press(&mut rt, Key::Text(c.to_string())));
        assert_eq!(rt.state.filter.text, "drop");
        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.filter.text, "", "Escape must clear the sidebar filter");
        // Focus stays in the filter after the first Escape so the visitor can type again right away.
        "sw".chars().for_each(|c| press(&mut rt, Key::Text(c.to_string())));
        assert_eq!(rt.state.filter.text, "sw");
    }

    #[test]
    fn theme_popover_opens_below_sticky_header_when_scrolled() {
        let mut rt = app().headless_runtime((1200.0, 3000.0), Env::new(false, 1.0));
        rt.frame(1.0);
        // At scrollY == 0, opening Theme places the popover cleanly 4px below the 57px header hairline.
        rt.click("theme");
        rt.frame(1.0);
        rt.frame(1.0);
        assert!(rt.state.theme_open);
        let at_top = rt.presented("theme-menu").expect("theme popover mounted at top").0;
        assert!(
            (at_top[1] - (page::TOP_HEIGHT + 4.0)).abs() <= 1.0,
            "at scrollY=0 popover opens 4px below 57px header at y=61: {at_top:?}"
        );
        press(&mut rt, Key::Escape);
        assert!(!rt.state.theme_open);
        assert_eq!(rt.state.theme_scroll_y, 0.0);

        // When scrolled 1200px down, the Theme popover opens directly below the 57px sticky header
        // inside the viewport (y = 1200 + 57 + 4 = 1261), not offscreen at the top of the document.
        rt.update(|s, _| {
            s.theme_open = true;
            s.theme_scroll_y = 1200.0;
        });
        rt.frame(1.0);
        rt.frame(1.0);
        let scrolled = rt.presented("theme-menu").expect("theme popover mounted while scrolled").0;
        assert!(
            (scrolled[1] - (1200.0 + page::TOP_HEIGHT + 4.0)).abs() <= 1.0,
            "scrolled popover must sit 4px below sticky header at y=1261, got {scrolled:?}"
        );
        press(&mut rt, Key::Escape);
        assert!(!rt.state.theme_open);
        assert_eq!(rt.state.theme_scroll_y, 0.0);
    }
}
