//! The docs of Lointain's components, drawn by Rune with those same components: every preview is
//! the component itself, to point at, focus and press. One page in web document mode, as the site
//! is: the browser scrolls real headings, words and links, and `--html` writes the same page out
//! for a browser without WebGPU. A prototype: Button and Icon button only.
//!
//! What it says comes from the code: the options from the doc comments in `crates/ui/src/button.rs`
//! and the examples' words and code from `examples.rs` (`source.rs` reads both). Only when to use a
//! button is written here (`page.rs`).

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use lointain_core::theme::{self, Theme};
use lointain_ui::Look;
use rune::{App, AppSpec};

mod examples;
mod page;
mod parts;
mod play;
pub mod source;

/// What a visitor changed.
#[derive(Default)]
pub struct Docs {
    /// Private Night instead of Air.
    pub night: bool,
    /// The examples showing their code.
    pub code: BTreeSet<&'static str>,
    /// The example whose code was copied last.
    pub copied: Option<&'static str>,
    pub play: play::Play,
}

impl Docs {
    fn look(&self) -> Look {
        let air = Theme::default_theme();
        if self.night {
            let t = theme::night(&air);
            Look::new(&t, t.space_color(0))
        } else {
            Look::new(&air, air.space_color(theme::DEFAULT_SPACE_HUE))
        }
    }
}

const SCENES: &[(&str, fn(&mut Docs))] = &[
    ("air", |_| {}),
    ("night", |s| s.night = true),
    ("code", |s| s.code.extend(examples::ALL.iter().map(|e| e.name).chain([play::NAME]))),
];

pub fn app() -> App<Docs> {
    // The fixed-width face Rune brings along, by name: a browser has no other for code.
    let families = ("Inter", if cfg!(target_arch = "wasm32") { "IBM Plex Mono" } else { "ui-monospace" });
    App::new(AppSpec { scenes: SCENES, families, ..AppSpec::new("Button · Lointain components", (1200.0, 900.0), Docs::default, page::view) }).web_document()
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
mod tests {
    use super::*;
    use rune::Env;

    #[test]
    fn every_option_and_example_says_what_it_is() {
        for item in ["Button", "IconButton"] {
            let all = source::options(item);
            assert!(all.len() > 5, "{item}: {} options", all.len());
            for o in all {
                assert!(!o.about.is_empty(), "{item}::{} has no doc comment", o.name);
            }
        }
        for e in examples::ALL {
            assert!(source::code(e.name).contains("utton::new("), "{}: its code is found", e.name);
            assert!(e.title().len() > 2, "{} has a title", e.name);
        }
        assert_eq!(source::choices("Size").len(), 3);
    }

    #[test]
    fn a_preview_is_pressed_and_a_control_changes_it() {
        let mut rt = app().headless_runtime((1200.0, 900.0), Env::new(false, 1.0));
        rt.frame(1.0);
        rt.click("play-button");
        assert_eq!(rt.state.play.presses, 1);
        rt.click("play-size-large");
        rt.frame(1.0);
        assert_eq!(rt.presented("play-button").unwrap().0[3], 42.0, "the large size's height");
        rt.click("play-disabled");
        rt.frame(1.0);
        rt.click("play-button");
        assert_eq!(rt.state.play.presses, 1, "a disabled button does nothing");
        rt.click("look-night");
        assert!(rt.state.night);
    }
}
