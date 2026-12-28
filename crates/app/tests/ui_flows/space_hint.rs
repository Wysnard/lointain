//! The hint of the Space's colour in what Lointain draws: every word still reads on it, private
//! browsing has none, and a website's card stays white.

use lointain::look::Look;
use lointain::look::wcag::wcag_contrast;
use lointain::state::State;
use lointain_core::theme::Theme;
use rune::color::{srgb_decode, srgb_encode};
use rune::{Color, ElementInfo, Runtime};

use crate::common::*;

/// The palette and some hard colours a person may type.
const SPACES: [&str; 11] =
    ["#8FB3E6", "#E7A3B1", "#8CCB9B", "#E2C27F", "#B9A3E3", "#B8B3A8", "#C8C8C8", "#FF0000", "#FFFF00", "#000000", "#1BA39C"];

/// The main screens, and one of each thing that floats.
const SCENES: &[&str] = &[
    "history", "history-select", "history-context", "history-keep-modal", "settings",
    "settings-colour", "settings-shortcuts", "settings-logins", "settings-extensions-09", "settings-extensions-shortcuts",
    "settings-general-import-preview", "start", "bar-empty", "bar-search", "focused-find",
    "tab-menu", "space-menu", "space-menu-custom", "confirm-delete-space", "welcome-look",
];

fn in_colour(scene: &str, hex: &str) -> Runtime<State> {
    run_scene(scene, (1280.0, 800.0), |s| {
        for sp in s.b.spaces.iter_mut().filter(|sp| !sp.private) {
            sp.color = Some(hex.into());
        }
    })
}

/// `fg` over an opaque `bg` as Rune draws it: mixed in sRGB (`wcag::blend` mixes in linear light).
fn over(fg: Color, bg: Color) -> Color {
    let mix = |f: f32, b: f32| srgb_decode(srgb_encode(f) * fg.a + srgb_encode(b) * (1.0 - fg.a));
    Color { r: mix(fg.r, bg.r), g: mix(fg.g, bg.g), b: mix(fg.b, bg.b), a: 1.0 }
}

/// What is behind the words at `i`: the last nearly solid thing drawn before them that they lie
/// wholly on, and what is over it. `None` on the window's frame, which is glass over the desktop:
/// `crates/ui`'s own tests hold its words.
fn behind(els: &[ElementInfo], i: usize) -> Option<Color> {
    let [x, y, w, h] = els[i].visible;
    els[..i].iter().filter(|e| !e.exiting).fold(None, |bg, e| {
        let [ex, ey, ew, eh] = e.visible;
        let holds = ex <= x + 0.5 && ey <= y + 0.5 && ex + ew >= x + w - 0.5 && ey + eh >= y + h - 0.5;
        let fill = e.fill.alpha(e.fill.a * e.opacity);
        if !holds {
            bg
        } else if fill.a > 0.8 {
            Some(over(fill, bg.unwrap_or(Color::WHITE)))
        } else {
            bg.map(|bg| over(fill, bg))
        }
    })
}

/// The words on the page's card and what floats over it that read less than 4.5:1.
fn faint(els: &[ElementInfo], from_x: f32) -> Vec<String> {
    let mut out = Vec::new();
    for (i, e) in els.iter().enumerate() {
        let (Some(words), Some(ink)) = (&e.text, e.text_color) else { continue };
        if words.trim().len() < 2 || e.disabled || e.exiting || e.opacity < 0.99 || e.visible[2] < 1.0 || e.visible[3] < 1.0 || e.visible[0] < from_x {
            continue;
        }
        let Some(bg) = behind(els, i) else { continue };
        let got = wcag_contrast(over(ink, bg), bg);
        if got < 4.5 {
            out.push(format!("{words:?} {got:.2} ({} on {})", ink.hex(), bg.hex()));
        }
    }
    out
}

#[test]
fn every_word_reads_in_every_space_colour() {
    let sidebar = Theme::default_theme().layout.sidebar_width;
    let mut wrong = Vec::new();
    for scene in SCENES {
        for hex in SPACES {
            let rt = in_colour(scene, hex);
            wrong.extend(faint(&rt.elements(), sidebar).into_iter().map(|w| format!("{scene} in {hex}: {w}")));
        }
    }
    assert!(wrong.is_empty(), "words too faint to read:\n  {}", wrong.join("\n  "));
}

fn card(rt: &Runtime<State>, key: &str) -> Color {
    find_el(&rt.elements(), key).fill
}

#[test]
fn a_website_lies_on_white_and_the_start_screen_on_the_hint() {
    let l = Look::new(&Theme::default_theme(), "#E7A3B1");
    assert_ne!(l.page, Color::WHITE);
    assert_eq!(card(&in_colour("demo", "#E7A3B1"), "page"), Color::WHITE, "it would flash before a white site");
    assert_eq!(card(&in_colour("start", "#E7A3B1"), "page"), l.page);
    assert_eq!(card(&in_colour("settings", "#E7A3B1"), "settings-root"), l.page);
}

#[test]
fn private_browsing_in_the_air_look_has_no_hint() {
    let rt = run_scene("private-start-theme", (1280.0, 800.0), |s| {
        s.b.spaces.iter_mut().for_each(|sp| sp.color = Some("#E7A3B1".into()));
    });
    assert_eq!(card(&rt, "page"), Color::WHITE);
}

#[test]
fn another_space_or_colour_reaches_the_page() {
    let mut rt = in_colour("settings", "#8FB3E6");
    let settle = |rt: &mut Runtime<State>, from: f64| (0..60).for_each(|i| {
        rt.frame(from + f64::from(i) / 60.0);
    });
    for (i, hex) in ["#E7A3B1", "#1BA39C", "#C8C8C8"].into_iter().enumerate() {
        rt.update(|s, _| s.b.spaces.iter_mut().for_each(|sp| sp.color = Some(hex.into())));
        settle(&mut rt, 1.0 + i as f64 * 2.0);
        assert_eq!(card(&rt, "settings-root").hex(), Look::new(&Theme::default_theme(), hex).page.hex(), "{hex}");
    }
}
