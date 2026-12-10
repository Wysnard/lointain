//! Lointain's web page, drawn by Rune. One app in web document mode: the browser scrolls a
//! semantic mirror of it (headings, paragraphs, real links, landmarks), and the canvas draws the
//! band in view. Run natively with `--html` it writes the same tree as static HTML, the page's
//! first paint and what crawlers and readers without WebGPU get. Every colour comes from
//! Lointain's bundled look, Air (`lointain_core::theme::Theme::default_theme`).

#![forbid(unsafe_code)]

use std::time::Duration;

use rune::{AppSpec, Cx, El, Tx, col};

pub mod hero;
pub mod look;
pub mod script;
mod sections;
mod ui;

use look::{Bp, CONTENT, Look};

pub const TITLE: &str = "Lointain · A keyboard-first browser for macOS";
/// The meta description; `site/build.sh` reads it from here.
pub const DESCRIPTION: &str = "Lointain is a minimal, opinionated browser for macOS that you drive from one command bar: tabs, history, searches and every command, a few letters away. Real Chromium draws the page.";

pub struct State {
    pub look: Look,
    pub demo: hero::Demo,
    pub bar: hero::Bar,
    /// Which space colour from Air's palette is previewed (0 = Blue / Personal).
    pub space_idx: usize,
    /// Which transparency level from `lointain_core::config::TRANSPARENCY` is previewed (2 = medium).
    pub glass_idx: usize,
    /// Play the hero's script when it comes into view. On in the browser; off natively, so the
    /// static export takes the bar at rest. Tests turn it on.
    pub autoplay: bool,
}

impl State {
    pub fn new() -> State {
        State {
            look: Look::air(),
            demo: hero::Demo::new(),
            bar: hero::Bar::default(),
            space_idx: 0,
            glass_idx: 2,
            autoplay: cfg!(target_arch = "wasm32"),
        }
    }

    pub fn select_space(&mut self, idx: usize) {
        self.space_idx = idx % self.look.t.spaces.len().max(1);
    }

    pub fn select_glass(&mut self, idx: usize) {
        self.glass_idx = idx % lointain_core::config::TRANSPARENCY.len();
    }
}

/// Named starting states for headless inspection (`--scene NAME --snap ...`).
pub const SCENES: &[(&str, fn(&mut State))] = &[
    ("air", |_| {}),
    ("work", |s| {
        s.select_space(1);
        s.select_glass(3);
    }),
    ("green", |s| {
        s.select_space(2);
        s.select_glass(1);
    }),
    ("solid", |s| {
        s.select_space(0);
        s.select_glass(0);
    }),
];

impl Default for State {
    fn default() -> State {
        State::new()
    }
}

pub fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    let (changed, _moving, wait) = s.bar.tick(t, &s.demo, &s.look);
    if let Some(wait) = wait {
        tx.wake_after(Duration::from_secs_f64(wait));
    }
    changed
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let bp = cx.layout_with("page", |r| Bp::of(r[2])).unwrap_or(Bp { at: 1040 });
    let look = &s.look;
    let gutter = bp.gutter();
    let framed = |e: El| e.w_full().max_w(CONTENT + 2.0 * gutter).px(gutter);
    col().key("page").w_full().fill(look.bg).items_center()
        .child(framed(sections::topbar(look, bp)))
        .child(framed(col().key("main").role("main").w_full()
            .child(hero::hero(s, cx, look, bp))
            .child(sections::features(s, look, bp))))
        .child(framed(sections::footer(look, bp)))
}

pub fn spec() -> AppSpec<State> {
    AppSpec { scenes: SCENES, poll: Some(poll), ..AppSpec::new(TITLE, (1200.0, 900.0), State::new, view) }
}

/// The page as an app: document mode, Rune's embedded Inter.
pub fn app() -> rune::App<State> {
    rune::App::new(spec()).web_document()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen(start))]
pub fn start() {
    #[cfg(target_arch = "wasm32")]
    if let Err(error) = app().try_run() {
        log_error(&error.to_string());
    }
    #[cfg(not(target_arch = "wasm32"))]
    app().run();
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn log_error(message: &str);
}

#[cfg(test)]
mod tests;
