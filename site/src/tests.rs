use rune::{Env, Runtime};

use super::*;

fn page_with(width: f32, s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, view, (width, 900.0), Env::new(true, 2.0));
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt
}

fn page(width: f32) -> Runtime<State> {
    page_with(width, State::new())
}

fn paths(rt: &Runtime<State>) -> Vec<String> {
    rt.elements().into_iter().filter(|e| !e.exiting).map(|e| e.path).collect()
}

/// The static page keeps the narrowest width's tree and switches styles with `@media`, so every
/// width must build the same elements.
#[test]
fn every_breakpoint_builds_the_same_tree() {
    let narrow = paths(&page(360.0));
    assert!(narrow.len() > 60, "{} elements", narrow.len());
    for w in [760.0, 1040.0, 1400.0] {
        let wide = paths(&page(w));
        let only: Vec<_> = wide.iter().filter(|p| !narrow.contains(p)).chain(narrow.iter().filter(|p| !wide.contains(p))).collect();
        assert!(only.is_empty(), "at {w}: {only:?}");
    }
}

#[test]
fn the_page_has_a_hero_three_features_and_a_footer() {
    let rt = page(1200.0);
    for key in ["hero", "hero-h", "bar", "fast", "appearance", "download", "window", "pins", "bar-rows"] {
        assert!(rt.presented(key).is_some(), "{key} is on the page");
    }
}

/// Every colour on the page is Air's: the site's sources name no colour of their own.
#[test]
fn no_colour_literals() {
    for (name, src) in [
        ("lib.rs", include_str!("lib.rs")),
        ("look.rs", include_str!("look.rs")),
        ("hero.rs", include_str!("hero.rs")),
        ("sections.rs", include_str!("sections.rs")),
        ("ui.rs", include_str!("ui.rs")),
    ] {
        for bad in ["oklch(", "oklcha(", "hex(\"#", "Color::WHITE", "Color::BLACK", "Color { r", "rgb("] {
            let hits: Vec<_> = src.lines().filter(|l| l.contains(bad) && !l.trim_start().starts_with("//")).collect();
            assert!(hits.is_empty(), "{name}: {bad} {hits:?}");
        }
        let hex = src.split("\"#").skip(1).find(|rest| {
            let digits = rest.chars().take_while(char::is_ascii_hexdigit).count();
            [3, 4, 6, 8].contains(&digits) && rest[digits..].starts_with('"')
        });
        assert!(hex.is_none(), "{name} holds a #hex colour: {hex:?}");
    }
}

#[test]
fn the_look_is_air() {
    let look = Look::air();
    let air = lointain_core::theme::Theme::default_theme();
    assert_eq!(look.t.name, "Air");
    assert!(!look.t.dark());
    assert_eq!(look.bg, look::color(&air.colors.page));
    assert_eq!(look.card, look::color(&air.colors.frame));
    assert_eq!(look.ink, look::color(&air.colors.ink));
    assert_eq!(look.accent, look::color(&air.colors.accent));
}

/// The bar's results are the browser's own ranking.
#[test]
fn the_bar_ranks_with_the_browser() {
    let s = State::new();
    let zoom = s.demo.rank("zoom");
    assert!(zoom.iter().any(|i| i.title == "Zoom in"), "{zoom:?}");
    let gnu = s.demo.rank("gnu");
    assert!(gnu.first().is_some_and(|i| i.title.contains("GNU")), "{gnu:?}");
    let sp = s.demo.rank("new sp");
    assert!(sp.iter().any(|i| i.title == "New space"), "{sp:?}");
    for q in script::QUERIES {
        assert!(s.demo.rank(q).len() >= 2, "{q}: the script moves the selection to row 1");
    }
}

/// Played through the app's own poll on Rune's virtual clock, the bar types every query and
/// opens a result.
#[test]
fn the_script_plays_and_the_page_card_follows() {
    let app = rune::App::new(spec()).web_document().init(|| {
        let mut s = State::new();
        s.autoplay = true;
        s
    });
    let mut rt = app.headless_runtime((1200.0, 900.0), Env::new(true, 2.0));
    rt.frame(0.0);
    rt.state.bar.visible(true, false);
    let mut texts = Vec::new();
    let mut t = 0.0;
    while t < script::cycle() + 0.5 {
        rt.frame(1.0 / 60.0);
        let b = &rt.state.bar.beat;
        if b.typed > 0 {
            texts.push(b.text());
        }
        t += 1.0 / 60.0;
    }
    for q in script::QUERIES {
        assert!(texts.iter().any(|x| x == q), "{q} was typed: {:?}", texts.last());
    }
    assert_ne!(rt.state.bar.page, "GNU Project", "a result was opened");
}

/// Between beats, with the springs at rest, a tick changes nothing and asks for no frame
/// before the next beat.
#[test]
fn ticks_between_beats_ask_for_nothing() {
    let mut s = State::new();
    s.bar.visible(true, false);
    let look = s.look.clone();
    let (mut changed_frames, mut frames) = (0, 0);
    let mut t = 0.0;
    while t < script::cycle() {
        let (changed, moving, wait) = s.bar.tick(t, &s.demo, &look);
        let wait = wait.expect("playing asks for a wake");
        assert!(moving || wait > 0.0 || changed, "{t}: a zero wait only while moving");
        frames += 1;
        changed_frames += usize::from(changed);
        t += 1.0 / 60.0;
    }
    assert!(changed_frames * 2 < frames, "most frames change nothing: {changed_frames} of {frames}");
}

/// Under reduced motion the hero never plays: it rests open on the first query.
#[test]
fn reduced_motion_keeps_the_bar_at_rest() {
    let mut s = State::new();
    s.autoplay = true;
    s.bar.visible(true, true);
    assert!(!s.bar.playing);
    assert_eq!(s.bar.beat, script::Beat::rest());
    let look = s.look.clone();
    let (changed, moving, wait) = s.bar.tick(1.0, &s.demo, &look);
    assert!(!changed && !moving && wait.is_none(), "no frames asked for");
}

/// Natively (the `--html` export) the hero never plays, so the static page shows the bar at
/// rest whatever the export's settle loop does.
#[test]
fn the_export_takes_the_bar_at_rest() {
    let mut rt = rune::App::new(spec()).web_document().headless_runtime((1200.0, 900.0), Env::new(true, 2.0));
    for _ in 0..240 {
        rt.frame(1.0 / 60.0);
    }
    assert!(!rt.state.autoplay, "native builds don't autoplay");
    assert!(!rt.state.bar.playing);
    assert_eq!(rt.state.bar.beat, script::Beat::rest());
}

/// Interactive Air swatches and transparency pills update state and keep the element tree stable.
#[test]
fn space_colour_and_transparency_controls_switch_cleanly() {
    let mut s = State::new();
    assert_eq!(s.space_idx, 0);
    assert_eq!(s.glass_idx, 2);
    s.select_space(1);
    s.select_glass(3);
    assert_eq!(s.space_idx, 1);
    assert_eq!(s.glass_idx, 3);
    // Wrapping stays in bounds.
    s.select_space(99);
    s.select_glass(99);
    assert!(s.space_idx < s.look.t.spaces.len());
    assert!(s.glass_idx < lointain_core::config::TRANSPARENCY.len());
    // Named scenes run cleanly and keep the same element tree.
    let base = paths(&page(1200.0));
    for (_, setup) in SCENES {
        let mut st = State::new();
        setup(&mut st);
        assert_eq!(paths(&page_with(1200.0, st)), base);
    }
}
