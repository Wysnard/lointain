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

use lointain_core::theme::{self, Theme};
use lointain_ui::Look;
use lointain_ui::dropdown::OpenMenu;
use rune::{App, AppSpec, TextEdit, Tx};

mod examples;
mod foundations;
pub mod jump;
mod live_bar;
mod live_side;
mod page;
pub mod pages;
mod parts;
mod play;
pub mod source;
mod web;

/// The page that is open, and what a visitor changed on it.
pub struct Docs {
    /// Its place in `pages::ALL`.
    pub page: usize,
    /// Private Night instead of Air.
    pub night: bool,
    /// The long examples showing all their code.
    pub code: BTreeSet<&'static str>,
    /// The example whose code was copied last.
    pub copied: Option<&'static str>,
    pub play: play::Play,
    pub filter: TextEdit,
    // What the examples set.
    swipe: bool,
    pdfs: bool,
    side: &'static str,
    glass: &'static str,
    keep: &'static str,
    menu: OpenMenu,
    space: String,
    browser: String,
    // Each field its own text: two that share one take the keys from each other.
    name: TextEdit,
    first: TextEdit,
    city: TextEdit,
    street: TextEdit,
    fixed: TextEdit,
    home: TextEdit,
    bare: TextEdit,
    find: TextEdit,
    hex: TextEdit,
    query: TextEdit,
    filter_space: TextEdit,
    confirm: TextEdit,
    page_name: TextEdit,
    pick: usize,
    opened: Option<usize>,
}

impl Default for Docs {
    fn default() -> Docs {
        Docs {
            page: pages::at(&web::path()),
            night: web::read_night(),
            code: BTreeSet::new(),
            copied: None,
            play: play::Play::default(),
            filter: TextEdit::new(""),
            swipe: true,
            pdfs: false,
            side: "left",
            glass: "medium",
            keep: "30",
            menu: OpenMenu::default(),
            space: "personal".into(),
            browser: "safari".into(),
            name: TextEdit::new(""),
            first: TextEdit::new(""),
            city: TextEdit::new(""),
            street: TextEdit::new(""),
            fixed: TextEdit::new(""),
            home: TextEdit::new(""),
            bare: TextEdit::new(""),
            find: TextEdit::new("dolomites"),
            hex: TextEdit::new("#12"),
            query: TextEdit::new("rust"),
            filter_space: TextEdit::new(""),
            confirm: TextEdit::new(""),
            page_name: TextEdit::new(""),
            pick: 0,
            opened: None,
        }
    }
}

/// Cached Air and Private Night themes, parsed once from `air.toml`.
pub(crate) fn theme_for(night: bool) -> &'static Theme {
    static THEMES: OnceLock<(Theme, Theme)> = OnceLock::new();
    let (air, dark) = THEMES.get_or_init(|| {
        let air = Theme::default_theme();
        let dark = theme::night(&air);
        (air, dark)
    });
    if night { dark } else { air }
}

/// Cached Air and Private Night looks (thread-local because `Look` holds `Rc<Theme>`).
fn look_for(night: bool) -> Look {
    thread_local! {
        static LOOKS: (Look, Look) = {
            let a = theme_for(false);
            let d = theme_for(true);
            (Look::new(a, a.space_color(theme::DEFAULT_SPACE_HUE)), Look::new(d, d.space_color(0)))
        };
    }
    LOOKS.with(|(air, dark)| if night { dark.clone() } else { air.clone() })
}

impl Docs {
    /// Turns to another page, as it opens.
    fn open(&mut self, page: usize) {
        let page = if page < pages::ALL.len() { page } else { 0 };
        *self = Docs { page, night: self.night, ..Docs::default() };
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

    fn live_bar(&mut self, show: live_bar::Show) {
        self.turn_to("command-bar");
        self.play.bar.show(show);
    }

    fn live_side(&mut self, show: live_side::Show) {
        self.turn_to("sidebar");
        self.play.side_bar.show(show);
    }

    fn look(&self) -> Look {
        look_for(self.night)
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
    ("sidebar-numbers", |s| s.live_side(live_side::Show::Numbers)),
    ("sidebar-keys", |s| s.live_side(live_side::Show::Keys)),
    ("button", |s| s.turn_to("button")),
    ("icon-button", |s| s.turn_to("icon-button")),
    ("switch", |s| s.turn_to("switch")),
    ("checkbox", |s| s.turn_to("checkbox")),
    ("segmented-control", |s| s.turn_to("segmented-control")),
    ("dropdown", |s| s.turn_to("dropdown")),
    ("text-field", |s| s.turn_to("text-field")),
    ("card", |s| s.turn_to("card")),
    ("control-row", |s| s.turn_to("control-row")),
    ("divider", |s| s.turn_to("divider")),
    ("empty-state", |s| s.turn_to("empty-state")),
    ("popover", |s| s.turn_to("popover")),
    ("menu", |s| s.turn_to("menu")),
    ("dialog", |s| s.turn_to("dialog")),
    ("notice", |s| s.turn_to("notice")),
    ("message", |s| s.turn_to("message")),
    ("badge", |s| s.turn_to("badge")),
    ("dot", |s| s.turn_to("dot")),
    ("key-cap", |s| s.turn_to("key-cap")),
    ("tab-row", |s| s.turn_to("tab-row")),
    ("tile", |s| s.turn_to("tile")),
    ("result-row", |s| s.turn_to("result-row")),
    ("colour", |s| s.turn_to("colour")),
    ("type", |s| s.turn_to("type")),
    ("shape", |s| s.turn_to("shape")),
    ("icons", |s| s.turn_to("icons")),
    ("dropdown-open", |s| {
        s.turn_to("dropdown");
        s.menu.open("space");
    }),
    ("night", |s| s.night = true),
    ("code", |s| s.code.extend(examples::ALL.iter().map(|e| e.name).chain([play::NAME]))),
];

pub fn app() -> App<Docs> {
    let title = pages::title_for(pages::at(&web::path()));
    // The fixed-width face Rune brings along, by name: a browser has no other for code.
    let families = ("Inter", if cfg!(target_arch = "wasm32") { "IBM Plex Mono" } else { "ui-monospace" });
    App::new(AppSpec { scenes: SCENES, families, ..AppSpec::new(title, (1200.0, 900.0), Docs::default, page::view) })
        .web_document()
        .on_url_change(|s, url, _| s.sync_url(url))
}

/// Extracts inline SVG strings for every `stroke!` / `stroke_thin!` icon in `crates/ui/src/icons.rs`
/// so static HTML exports of `icons.html` render crisp stroke glyphs even without WebGPU.
#[cfg(not(target_arch = "wasm32"))]
fn icon_svgs() -> std::collections::HashMap<String, String> {
    let src = include_str!("../../ui/src/icons.rs");
    let mut map = std::collections::HashMap::new();
    for line in src.lines() {
        let trimmed = line.trim();
        let (thin, rest) = if let Some(r) = trimmed.strip_prefix("stroke_thin!(") {
            (true, r)
        } else if let Some(r) = trimmed.strip_prefix("stroke!(") {
            (false, r)
        } else {
            continue;
        };
        let Some((name, after_name)) = rest.split_once(',') else { continue };
        let Some((_, after_raw)) = after_name.split_once("r#\"") else { continue };
        let Some((paths, _)) = after_raw.rsplit_once("\"#)") else { continue };
        let sw = if thin { "1.45" } else { "1.7" };
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="{sw}" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{paths}</svg>"#
        );
        map.insert(name.trim().to_string(), svg);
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
        } else if label.contains(": ") && !label.starts_with("Copy ") {
            // Dropdown triggers draw `CHEVRON_DOWN` at 12px (`crates/ui/src/dropdown.rs`).
            Some(("CHEVRON_DOWN", 12))
        } else if bar && let Some(name) = bar_icon(label) {
            Some((name, 16))
        } else {
            match label {
                "Reload" => Some(("RELOAD", 16)),
                "Back" => Some(("BACK", 16)),
                "Settings" => Some(("SETTINGS", 16)),
                "Save name" => Some(("CHECK", 16)),
                "Find in page" => Some(("SEARCH", 16)),
                "Clear search" => Some(("CLOSE", 14)),
                "Delete" | "Remove from history" => Some(("TRASH", 16)),
                "Copy link" => Some(("LINK", 15)),
                "Close tab" => Some(("CLOSE", 15)),
                "Move to Space" => Some(("MOVE_SPACE", 15)),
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
        "Reset all settings to defaults" | "Scope: Reset settings" | "Delete this space" => "TRASH",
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

/// The icons of the pages made of small pieces that have no name to a screen reader, from the top.
#[cfg(not(target_arch = "wasm32"))]
fn quiet_icons(slug: &str) -> Vec<&'static str> {
    const GLOBE: &str = "GLOBE";
    match slug {
        "sidebar" => [
            // The live one: its toolbar, address, tiles, kept tab, folder, tabs and foot.
            &["SIDEBAR", "FORWARD", "LOCK", GLOBE, GLOBE, GLOBE, "BOOKMARK_FILLED", GLOBE, "PLUS", "CHEVRON_DOWN", "FOLDER", GLOBE, GLOBE, GLOBE, GLOBE, GLOBE, "CLOSE", "PLUS", "PALETTE"][..],
            // Usage, then the folders.
            &["LOCK", "PLUS", GLOBE, GLOBE],
            &["CHEVRON_DOWN", "FOLDER", GLOBE, GLOBE, "CHEVRON_RIGHT", "FOLDER"],
        ]
        .concat(),
        "tab-row" => vec![GLOBE, "CLOSE", GLOBE, GLOBE, GLOBE, GLOBE, GLOBE, GLOBE],
        "tile" => vec![GLOBE; 7],
        "key-cap" => vec!["RETURN"; 2],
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
        (w == h && sides.all(|s| s.starts_with("opacity:"))).then_some(())
    };
    let (mut out, mut rest, mut left) = (String::with_capacity(html.len() + 8192), html, names.iter());
    while let Some(at) = rest.find("\"></div>") {
        let class = rest[..at].rsplit("<div class=\"").next().unwrap_or_default();
        out.push_str(&rest[..at + 2]);
        if !class.contains(['"', '<', ' ']) && square(class).is_some() {
            let name = left.next().unwrap_or_else(|| panic!("the {slug} page has more icons than `quiet_icons` names"));
            // Quiet, as the live ones are.
            out.push_str(&svgs[*name].replace(r#"width="20" height="20""#, r#"width="100%" height="100%" style="opacity:.72""#));
        }
        rest = &rest[at + 2..];
    }
    out.push_str(rest);
    assert_eq!(left.count(), 0, "the {slug} page has fewer icons than `quiet_icons` names");
    out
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
    let tmp_dir = std::env::temp_dir().join(format!("lointain-docs-{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");

    // Pre-warm shared source & theme caches once before parallel threads start.
    let _ = theme_for(false);
    let _ = theme_for(true);
    web::set_static_export(true);

    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(pages::ALL.len()).min(8);
    let chunk = pages::ALL.len().div_ceil(workers);
    std::thread::scope(|scope| {
        for slice in pages::ALL.chunks(chunk) {
            let template_src = &template_src;
            let tmp_dir = &tmp_dir;
            scope.spawn(move || {
                for p in slice {
                    let tpl = tmp_dir.join(format!("{}.html", p.slug));
                    std::fs::write(&tpl, template_src.replace("__TITLE__", p.title)).expect("write temp template");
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
                        let mut html = still_icons(p.slug, &return_keys(&inject_static_icons(p.slug, &raw)));
                        if p.slug == "command-bar" {
                            html = still_bars(&html);
                        }
                        if matches!(p.slug, "command-bar" | "result-row") {
                            html = return_signs(&html);
                        }
                        let _ = std::fs::write(&dest, html);
                    }
                }
            });
        }
    });

    if let Some(first) = pages::ALL.first() {
        std::fs::copy(out.join(format!("{}.html", first.slug)), out.join("index.html")).expect("copy index.html");
    }
    web::set_static_export(false);
    let _ = std::fs::remove_dir_all(&tmp_dir);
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
            web::set_static_export(true);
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
            // The rules of AGENTS.md: a preview on every page about a component, and one that really
            // works on every page about a component put together from others.
            assert!(p.sections.is_some() || p.play.is_some() || p.live.is_some(), "{} has a preview to try: give its Page a `play`, or a `live`", p.slug);
            assert!(p.group != "Put together" || p.live.is_some(), "{} is put together from other components: give its Page a `live` one, with its states and keys", p.slug);
            assert!(p.sections.is_some() || !p.when.is_empty(), "{} says when to use it", p.slug);
            if p.item.is_empty() {
                assert!(p.sections.is_some() || !p.pieces.is_empty(), "{} says what it is made of", p.slug);
                continue;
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
                ui_files(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
    }

    /// AGENTS.md: a new shared component comes with its page, in the same change. The files are
    /// read from the folder, so a new one joins by itself.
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
            missing.extend(types.iter().filter(|t| !pages::ALL.iter().any(|p| p.item == t.as_str())).map(|t| format!("{file}::{t}: add a Page with `item: \"{t}\"`")));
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
    fn the_options_are_what_the_code_says() {
        let find = |item: &'static str, name: &str| source::options(item).iter().find(|o| o.name == name).unwrap_or_else(|| panic!("no {name}"));
        let v = find("Button", "variant");
        assert_eq!((v.choices.as_str(), v.default.as_str()), ("Primary, Secondary, Quiet", "Secondary"));
        assert!(v.about.ends_with("Shorter: `primary`, `primary_if`, `quiet`."), "{}", v.about);
        assert_eq!(find("IconButton", "variant").default, "Quiet", "each component has its own default");
        assert_eq!(find("Button", "size").default, "Medium");
        assert_eq!(find("Button", "danger").choices, "on, off");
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
    fn a_preview_is_pressed_and_a_control_changes_it() {
        let mut rt = app().headless_runtime((1200.0, 4000.0), Env::new(false, 1.0));
        rt.state.turn_to("button");
        rt.frame(1.0);
        rt.click("play-live");
        assert_eq!(rt.state.play.presses, 1);
        rt.click("play-size-large");
        rt.frame(1.0);
        assert_eq!(rt.presented("play-live").unwrap().0[3], 42.0, "the large size's height");
        rt.click("play-disabled");
        rt.frame(1.0);
        rt.click("play-live");
        assert_eq!(rt.state.play.presses, 1, "a disabled button does nothing");
        rt.click("look-night");
        assert!(rt.state.night);
    }

    #[test]
    fn the_words_have_their_column_at_every_width() {
        for (w, at_least) in [(390.0, 350.0), (760.0, 700.0), (1000.0, 700.0), (1200.0, 700.0), (1600.0, 720.0)] {
            let mut rt = app().headless_runtime((w, 3000.0), Env::new(false, 1.0));
            rt.state.turn_to("button");
            rt.frame(1.0);
            rt.frame(1.0);
            let [x, _, width, _] = rt.presented("button-page").unwrap().0;
            assert!(width >= at_least && x + width <= w, "{w}: {width} wide at {x}");
            let [x, _, width, _] = rt.presented("look-night").unwrap().0;
            assert!(x + width <= w - 16.0, "{w}: the look switch ends at {}", x + width);
        }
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
    fn a_dropdown_opens_moves_picks_and_closes() {
        let mut rt = app().headless_runtime((1200.0, 4000.0), Env::new(false, 1.0));
        rt.state.turn_to("dropdown");
        rt.frame(1.0);
        rt.click("space");
        rt.frame(1.0);
        rt.frame(1.0);
        let ([_, y, _, h], [_, menu, ..]) = (rt.presented("space").unwrap().0, rt.presented("space-menu").expect("the menu shows").0);
        assert!(menu >= y + h && menu < y + h + 12.0, "the menu is right under the dropdown: {menu}, {}", y + h);
        // The mouse moving, over the menu or away from it, takes no keys.
        for y in [menu + 20.0, menu + 400.0] {
            rt.pointer_move(rt.presented("space").unwrap().0[0] + 160.0, y);
            rt.frame(1.0);
        }
        // Down one and up two from the first: it stops at the first.
        for key in [Key::Down, Key::Up, Key::Up] {
            press(&mut rt, key);
        }
        press(&mut rt, Key::Enter);
        assert_eq!((rt.state.space.as_str(), rt.state.menu.is("space")), ("personal", false));
        press(&mut rt, Key::Down);
        assert!(rt.state.menu.is("space"), "the keys went back to the dropdown, and down opens it");
        press(&mut rt, Key::End);
        press(&mut rt, Key::Enter);
        rt.frame(1.0);
        assert_eq!((rt.state.space.as_str(), rt.state.menu.is("space")), ("trips", false));

        // Tab, Escape, and a press elsewhere, close it and pick nothing.
        press(&mut rt, Key::Down);
        press(&mut rt, Key::Tab);
        assert!(!rt.state.menu.is("space"));
        press(&mut rt, Key::Down);
        rt.frame(1.0);
        rt.frame(1.0);
        assert!(rt.state.menu.is("space"), "the down arrow opens it");
        press(&mut rt, Key::Escape);
        assert!(!rt.state.menu.is("space"));
        rt.frame(1.0);
        rt.click("space");
        rt.frame(1.0);
        assert!(rt.state.menu.is("space"), "a click opens it again after Escape");
        rt.pointer_move(5.0, 900.0);
        rt.pointer_down(5.0, 900.0);
        rt.pointer_up(5.0, 900.0);
        rt.frame(1.0);
        assert_eq!((rt.state.space.as_str(), rt.state.menu.is("space")), ("trips", false));
    }

    /// The rules are checked in `live_bar.rs`; here, that the keys and the pointer reach them.
    #[test]
    fn the_command_bar_answers_as_you_type() {
        let mut rt = app().headless_runtime((1200.0, 6000.0), Env::new(false, 1.0));
        rt.state.turn_to("command-bar");
        rt.frame(1.0);
        let has = |rt: &Runtime<Docs>, words: &str| rt.elements().iter().any(|e| !e.exiting && e.path.contains("live-frame") && (e.text.as_deref() == Some(words) || e.label.as_deref() == Some(words)));
        rt.click("live-bar");
        "rust".chars().for_each(|c| press(&mut rt, Key::Text(c.to_string())));
        assert!(has(&rt, "Rust async book") && has(&rt, "4 results"), "the browser's ranking");
        press(&mut rt, Key::Enter);
        assert!(has(&rt, "Would search for “rust”"));
        press(&mut rt, Key::Down);
        press(&mut rt, Key::Enter);
        assert!(has(&rt, "Would switch to “Rust async book”"), "the next row");
        "git".chars().for_each(|c| press(&mut rt, Key::Text(c.to_string())));
        assert_eq!(rt.state.play.bar.words(), "git", "after Return the next word starts afresh");
        rt.click("live-agent");
        rt.frame(1.0);
        press(&mut rt, Key::Text("s".into()));
        assert_eq!(rt.state.play.bar.words(), "gits", "a press on the agent's line leaves the keys in the field");
        press(&mut rt, Key::Escape);
        assert!(has(&rt, "RECENT"), "empty again");
        rt.click("live-agent");
        rt.frame(1.0);
        "hut".chars().for_each(|c| press(&mut rt, Key::Text(c.to_string())));
        press(&mut rt, Key::Enter);
        assert!(has(&rt, "Would ask your agent: “hut”"), "the task it asked for goes to the agent");
        press(&mut rt, Key::Escape);
        // The page's own buttons put it in the middle of things, and give it the keys.
        rt.click("show-scope");
        rt.frame(1.0);
        assert!(rt.presented("live-scope").is_some());
        press(&mut rt, Key::Escape);
        assert!(rt.presented("live-scope").is_none_or(|_| !has(&rt, "Scope: Italy trip")));
        rt.click("show-destructive");
        rt.frame(1.0);
        rt.frame(1.0);
        rt.click("live-row-1");
        rt.frame(1.0);
        assert!(has(&rt, "Settings") && has(&rt, "APPEARANCE"), "Cancel goes back to the settings, as in the browser");
        // No row is cut where the list ends, whatever it lists.
        for (show, words) in live_bar::SHOWS {
            for w in [390.0, 1200.0] {
                let mut rt = app().headless_runtime((w, 6000.0), Env::new(false, 1.0));
                rt.state.live_bar(show);
                rt.frame(1.0);
                rt.frame(1.0);
                let [_, y, _, h] = rt.elements().iter().find(|e| e.path.contains("live-frame") && e.key.as_deref() == Some("bar-list")).expect("the list").rect;
                let cut = rt.elements().iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("live-row-")) && e.rect[1] < y + h - 1.0 && e.rect[1] + e.rect[3] > y + h + 1.0).count();
                assert_eq!(cut, 0, "{words} at {w}");
            }
        }
        for w in [390.0, 700.0, 1000.0, 1600.0] {
            let mut rt = app().headless_runtime((w, 6000.0), Env::new(false, 1.0));
            rt.state.live_bar(live_bar::Show::Results);
            rt.frame(1.0);
            rt.frame(1.0);
            let ([fx, _, fw, _], [x, _, bw, _]) = (rt.presented("live-frame").unwrap().0, rt.presented("live-foot").unwrap().0);
            assert!(x >= fx && x + bw <= fx + fw, "{w}: the bar stays in its frame");
        }
    }

    /// The rules are checked in `live_side.rs`; here, that the pointer and the keys reach them.
    #[test]
    fn the_sidebar_does_what_is_pressed() {
        let mut rt = app().headless_runtime((1200.0, 6000.0), Env::new(false, 1.0));
        rt.state.turn_to("sidebar");
        rt.frame(1.0);
        let named = |rt: &Runtime<Docs>, words: &str| rt.elements().iter().find(|e| !e.exiting && e.path.contains("side-window") && e.label.as_deref() == Some(words)).and_then(|e| e.key.clone());
        let page = |rt: &Runtime<Docs>| rt.elements().iter().find(|e| !e.exiting && e.path.contains("side-page")).and_then(|e| e.text.clone()).unwrap_or_default();
        let click = |rt: &mut Runtime<Docs>, words: &str| {
            let key = named(rt, words).unwrap_or_else(|| panic!("nothing says {words}"));
            rt.click(&key);
            rt.frame(1.0);
            rt.frame(1.0);
        };
        assert_eq!(page(&rt), "Rust async book");
        click(&mut rt, "Tide, asleep");
        assert_eq!(page(&rt), "Tide", "a press wakes it");
        click(&mut rt, "Close Tide");
        assert!(named(&rt, "Tide").is_none() && page(&rt) != "Tide");
        click(&mut rt, "Recipes");
        assert!(named(&rt, "Mushroom risotto").is_none(), "folded");
        click(&mut rt, "Stop keeping Hacker News");
        assert!(named(&rt, "Stop keeping Hacker News").is_none());
        click(&mut rt, "New tab");
        assert_eq!(page(&rt), "Zoom Earth");
        click(&mut rt, "Space Italy trip");
        assert!(named(&rt, "Trenitalia").is_some());
        // The keys, from the page's own button.
        rt.click("show-keys");
        rt.frame(1.0);
        rt.frame(1.0);
        assert!(named(&rt, "Sidebar keys").is_some());
        press(&mut rt, Key::Up);
        press(&mut rt, Key::Enter);
        assert_eq!(page(&rt), "The Rust Programming Language");
        assert!(named(&rt, "Sidebar keys").is_none(), "Return gives the keys to the page");
        for w in [390.0, 700.0, 1000.0, 1600.0] {
            let mut rt = app().headless_runtime((w, 6000.0), Env::new(false, 1.0));
            rt.state.turn_to("sidebar");
            rt.frame(1.0);
            rt.frame(1.0);
            let ([fx, _, fw, _], [x, _, bw, _]) = (rt.presented("live-frame").unwrap().0, rt.presented("side-window").unwrap().0);
            assert!(x >= fx && x + bw <= fx + fw, "{w}: the window stays in its frame");
        }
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
    fn a_field_takes_text_and_a_disabled_one_does_not() {
        let mut rt = app().headless_runtime((1200.0, 4000.0), Env::new(false, 1.0));
        rt.state.turn_to("text-field");
        rt.frame(1.0);
        rt.click("name");
        rt.frame(1.0);
        "Travel".chars().for_each(|c| press(&mut rt, Key::Text(c.to_string())));
        assert_eq!(rt.state.name.text, "Travel");
        rt.click("name-off");
        rt.frame(1.0);
        "!".chars().for_each(|c| press(&mut rt, Key::Text(c.to_string())));
        assert_eq!((rt.state.name.text.as_str(), rt.state.fixed.text.as_str()), ("Travel", ""));
    }
}
