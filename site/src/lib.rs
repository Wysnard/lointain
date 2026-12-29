//! Lointain's web page, drawn by Rune. One app in web document mode: the browser scrolls a
//! semantic mirror of it (headings, paragraphs, real links, landmarks), and the canvas draws the
//! band in view. Run natively with `--html` it writes the same tree as static HTML, the page's
//! first paint and what crawlers and readers without WebGPU get. Every colour comes from
//! Lointain's bundled look, Air (`lointain_core::theme::Theme::default_theme`).

#![forbid(unsafe_code)]

use std::time::Duration;

use lointain_core::TabId;
use lointain_core::commands::{Item, Kind, Target};
use rune::{AppSpec, Cx, El, Key, KeyEvent, Tx, col};

pub mod hero;
pub mod look;
pub mod script;
mod sections;
mod ui;

use look::{Bp, CONTENT, Look};

pub const TITLE: &str = "Lointain · A keyboard-first browser for macOS";
/// The meta description; `site/build.sh` reads it from here.
pub const DESCRIPTION: &str = "Lointain is a minimal, opinionated browser for macOS that you drive from one command bar: tabs, history, searches and commands, a few letters away. Real Chromium draws the page.";

pub struct State {
    pub look: Look,
    pub demo: hero::Demo,
    pub bar: hero::Bar,
    /// Which space of `demo.browser` is active in the sidebar (0 = Personal, 1 = Work).
    pub active_space: usize,
    /// Which colour from Air's 6-swatch palette tints the active space (0 = Blue).
    pub space_idx: usize,
    /// Which transparency level from `lointain_core::config::TRANSPARENCY` is previewed (2 = medium).
    pub glass_idx: usize,
    /// Currently selected tab id in `demo.browser` (may be a pinned tile or a regular tab).
    pub active_tab: Option<TabId>,
    /// Play the hero's script when it comes into view. On in the browser; off natively, so the
    /// static export takes the bar at rest. Tests turn it on.
    pub autoplay: bool,
}

impl State {
    pub fn new() -> State {
        let demo = hero::Demo::new();
        let active_tab = demo.browser.spaces[0].active.or_else(|| demo.browser.spaces[0].tabs.first().copied());
        State {
            look: Look::air(),
            demo,
            bar: hero::Bar::default(),
            active_space: 0,
            space_idx: 0,
            glass_idx: 2,
            active_tab,
            autoplay: cfg!(target_arch = "wasm32"),
        }
    }

    /// Switches the demo window to a real space in `demo.browser`, updating its tint and active
    /// page/host to match that space's own active tab.
    pub fn select_browser_space(&mut self, idx: usize) {
        let n = self.demo.browser.spaces.len().max(1);
        let idx = idx % n;
        self.active_space = idx;
        self.space_idx = idx % self.look.t.spaces.len().max(1);
        if let Some(sp_id) = self.demo.browser.spaces.get(idx).map(|s| s.id) {
            let _ = self.demo.browser.switch_space(sp_id);
        }
        if let Some(sp) = self.demo.browser.spaces.get(idx) {
            let id = sp.active.or_else(|| sp.tabs.first().copied());
            self.active_tab = id;
            if let Some(tab) = id.and_then(|t| self.demo.browser.tab(t)) {
                self.bar.page = tab.title.clone();
                self.bar.host = lointain_core::url::host(&tab.url).unwrap_or_else(|| "lointain.app".into());
            }
        }
    }

    /// Selects a real tab (pinned or regular) in `demo.browser`, switching to its owning space.
    pub fn select_browser_tab(&mut self, id: TabId) {
        if let Some((sp_idx, sp_id)) = self.demo.browser.spaces.iter().enumerate()
            .find(|(_, sp)| sp.pinned.contains(&id) || sp.tabs.contains(&id))
            .map(|(i, sp)| (i, sp.id))
        {
            self.active_space = sp_idx;
            self.space_idx = sp_idx % self.look.t.spaces.len().max(1);
            let _ = self.demo.browser.switch_space(sp_id);
            let _ = self.demo.browser.select_tab(id);
            self.active_tab = Some(id);
            if let Some(tab) = self.demo.browser.tab(id) {
                self.bar.page = tab.title.clone();
                self.bar.host = lointain_core::url::host(&tab.url).unwrap_or_else(|| "lointain.app".into());
            }
        }
    }

    pub fn select_space(&mut self, idx: usize) {
        self.space_idx = idx % self.look.t.spaces.len().max(1);
    }

    pub fn select_glass(&mut self, idx: usize) {
        self.glass_idx = idx % lointain_core::config::TRANSPARENCY.len();
    }

    /// The demo window's tinted frame colour with the active transparency level applied.
    pub fn frame_fill(&self) -> rune::Color {
        let alpha = lointain_core::config::TRANSPARENCY
            .get(self.glass_idx)
            .map(|(_, g)| *g)
            .unwrap_or(0.45);
        self.look.frame_for(self.space_idx).alpha(1.0 - alpha)
    }

    /// Runs a ranked bar choice (from Enter, a row click, or the autoplay script).
    pub fn apply_bar_choice(&mut self, item: &Item) {
        match (&item.kind, &item.target) {
            (Kind::Tab, Target::Tab(id)) => {
                self.select_browser_tab(*id);
            }
            (Kind::Space, Target::Space(id)) => {
                if let Some(idx) = self.demo.browser.spaces.iter().position(|sp| sp.id == *id) {
                    self.select_browser_space(idx);
                }
            }
            (Kind::History | Kind::Open | Kind::Search, _) => {
                let host = hero::host_of(item, &self.demo.browser);
                self.bar.page = item.title.clone();
                self.bar.host = host;
                // Keep the active regular tab slot selected without duplicating any sibling tab.
                if let Some(sp) = self.demo.browser.spaces.get(self.active_space) {
                    if self.active_tab.is_none_or(|t| !sp.tabs.contains(&t)) {
                        self.active_tab = sp.tabs.first().copied();
                    }
                }
            }
            _ => {}
        }
    }
}

/// Named starting states for headless inspection (`--scene NAME --snap ...`).
pub const SCENES: &[(&str, fn(&mut State))] = &[
    ("air", |_| {}),
    ("work", |s| {
        s.select_browser_space(1);
        s.select_glass(3);
    }),
    ("green", |s| {
        s.select_space(2);
        s.select_glass(1);
    }),
    ("solid", |s| {
        s.select_browser_space(0);
        s.select_glass(0);
    }),
];

impl Default for State {
    fn default() -> State {
        State::new()
    }
}

pub fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    let (changed, _moving, wait, picked) = s.bar.tick(t, &s.demo, &s.look);
    if let Some(ref item) = picked {
        s.apply_bar_choice(item);
    }
    if let Some(wait) = wait {
        tx.wake_after(Duration::from_secs_f64(wait));
    }
    changed || picked.is_some()
}

/// Window-level shortcut: pressing `/` focuses the demo command bar without colliding with
/// browser-reserved shortcuts like ⌘T. Typing, arrows, Enter, Backspace and Space are handled
/// directly by the real `rune::text_input` inside the bar.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt {
        if let Key::Text(t) = &ev.key {
            if t == "/" && !s.bar.interactive {
                s.bar.enter_interactive();
                tx.focus(hero::BAR_INPUT, true);
                tx.instant();
                return true;
            }
        }
    }
    false
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let bp = cx.layout_with("page", |r| Bp::of(r[2])).unwrap_or(Bp { at: 1040 });
    let look = &s.look;
    let gutter = bp.gutter();
    let framed = |e: El| e.w_full().max_w(CONTENT + 2.0 * gutter).px(gutter);
    col().key("page").w_full().fill(look.background).items_center()
        .child(framed(sections::topbar(look, bp)))
        .child(framed(col().key("main").role("main").w_full()
            .child(hero::hero(s, cx, look, bp))
            .child(sections::features(s, look, bp))))
        .child(framed(sections::footer(look, bp)))
}

pub fn spec() -> AppSpec<State> {
    AppSpec {
        scenes: SCENES,
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new(TITLE, (1200.0, 900.0), State::new, view)
    }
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
