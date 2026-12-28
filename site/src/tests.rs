use rune::{Env, Key, KeyEvent, Mods, Runtime};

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
    let narrow = paths(&page(280.0));
    assert!(narrow.len() > 60, "{} elements", narrow.len());
    for w in [360.0, 760.0, 1040.0, 1200.0, 1400.0] {
        let wide = paths(&page(w));
        let only: Vec<_> = wide.iter().filter(|p| !narrow.contains(p)).chain(narrow.iter().filter(|p| !wide.contains(p))).collect();
        assert!(only.is_empty(), "at {w}: {only:?}");
    }
}

#[test]
fn the_page_has_a_hero_three_features_and_a_footer() {
    let rt = page(1200.0);
    for key in ["hero", "hero-h", "bar", "fast", "appearance", "download", "window", "pins", "bar-list", "bar-input", "tab-0", "tab-1", "tab-2"] {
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
    assert_eq!(look.background, look::paint(air.colors.background));
    assert_eq!(look.sidebar, look::paint(air.colors.sidebar));
    assert_eq!(look.foreground, look::paint(air.colors.foreground));
    assert_eq!(look.primary, look::paint(air.colors.primary));
}

/// The bar's results are the browser's own ranking.
#[test]
fn the_bar_ranks_with_the_browser() {
    let s = State::new();
    let zoom = s.demo.rank("zoom");
    assert!(zoom.iter().any(|i| i.title == "Zoom in"), "{zoom:?}");
    let gnu = s.demo.rank("gnu");
    assert_eq!(gnu[0].kind, lointain_core::commands::Kind::Search);
    assert_eq!(gnu[1].title, "GNU Project");
    let work = s.demo.rank("work");
    // A Space's name searches the web first; the Space is the next row down.
    assert!(work.first().is_some_and(|i| i.kind == lointain_core::commands::Kind::Search), "{work:?}");
    assert!(work.get(1).is_some_and(|i| i.kind == lointain_core::commands::Kind::Space && i.title == "Work"), "{work:?}");
    for q in script::QUERIES {
        assert!(s.demo.rank(q).len() >= 2, "{q}: the script moves the selection to row 1");
    }
}

/// Played through the app's own poll on Rune's virtual clock, the bar types every query,
/// opens only real pages with matching hosts, and switches cleanly to the real Work space
/// (with Work's own tabs and pins).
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
    let mut saw_zoom_earth = false;
    let mut saw_work_space = false;
    let mut t = 0.0;
    while t < script::cycle() + 0.5 {
        rt.frame(1.0 / 60.0);
        let b = &rt.state.bar.beat;
        if b.typed > 0 {
            texts.push(b.text());
        }
        assert_ne!(rt.state.bar.page, "New Space", "a command must never appear as an open page");
        if rt.state.bar.page == "Zoom Earth" {
            assert_eq!(rt.state.bar.host, "zoom.earth", "address host follows the opened page");
            saw_zoom_earth = true;
        }
        if rt.state.active_space == 1 {
            assert_eq!(rt.state.bar.page, "Air Redesign", "Work space shows its own active tab");
            saw_work_space = true;
        }
        t += 1.0 / 60.0;
    }
    for q in script::QUERIES {
        assert!(texts.iter().any(|x| x == q), "{q} was typed: {:?}", texts.last());
    }
    assert!(saw_zoom_earth, "Zoom Earth opened with matching host");
    assert!(saw_work_space, "Work query switched to Work space");
}

/// Focusing the real `rune::text_input` command bar (`/` or click), typing letters and spaces,
/// moving selection, and pressing Enter opens the chosen tab/space/search cleanly, holds it on
/// screen past 3s without autoplay overwriting it, never duplicates tabs, and never leaks GNU copy.
#[test]
fn typing_into_the_hero_bar_ranks_and_opens_results() {
    let app = rune::App::new(spec()).web_document().init(|| {
        let mut s = State::new();
        s.autoplay = true;
        s
    });
    let mut rt = app.headless_runtime((1200.0, 900.0), Env::new(true, 2.0));
    rt.frame(0.0);

    // `/` focuses the real text_input and clears the scripted query.
    rt.key(KeyEvent { key: Key::Text("/".into()), mods: Mods::default() });
    rt.frame(0.0);
    assert!(rt.state.bar.interactive);
    assert!(rt.state.bar.query.focused, "text_input takes real focus");
    for ch in ["r", "u", "s", "t"] {
        rt.key(KeyEvent { key: Key::Text(ch.into()), mods: Mods::default() });
        rt.frame(0.0);
    }
    assert_eq!(rt.state.bar.active_query(), "rust");
    rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
    rt.frame(0.0);
    assert_eq!(rt.state.bar.active_sel(), 1);
    rt.key(KeyEvent { key: Key::Up, mods: Mods::default() });
    rt.frame(0.0);
    assert_eq!(rt.state.bar.active_sel(), 0);
    rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
    rt.frame(0.0);
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    rt.frame(0.0);
    assert_eq!(rt.state.bar.page, "Rust");
    assert_eq!(rt.state.bar.host, "rust-lang.org");
    assert!(!rt.state.bar.interactive);
    assert_eq!(rt.state.active_tab, Some(rt.state.demo.browser.spaces[0].tabs[1]), "Rust tab selected in place");

    // Autoplay must NOT overwrite the visitor's choice 4 seconds later.
    for _ in 0..240 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.bar.page, "Rust", "chosen page stays on screen during idle hold");

    // Reopen with `/`, type a query with a space ("weather paris"), and open a search:
    // space inserts cleanly and the fallback page holds NO GNU copy.
    rt.key(KeyEvent { key: Key::Text("/".into()), mods: Mods::default() });
    rt.frame(0.0);
    for ch in ["w", "e", "a", "t", "h", "e", "r", " ", "p", "a", "r", "i", "s"] {
        rt.key(KeyEvent { key: Key::Text(ch.into()), mods: Mods::default() });
        rt.frame(0.0);
    }
    assert_eq!(rt.state.bar.active_query(), "weather paris");
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    rt.frame(0.0);
    let pc = hero::page_content(&rt.state.bar.page, &rt.state.bar.host);
    assert!(!pc.summary.contains("GNU"), "arbitrary search must never show GNU copy: {}", pc.summary);

    // Selecting a Work pinned tab ("figma") from Personal switches cleanly to Work space.
    rt.key(KeyEvent { key: Key::Text("/".into()), mods: Mods::default() });
    rt.frame(0.0);
    for ch in ["f", "i", "g", "m", "a"] {
        rt.key(KeyEvent { key: Key::Text(ch.into()), mods: Mods::default() });
        rt.frame(0.0);
    }
    rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
    rt.frame(0.0);
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    rt.frame(0.0);
    assert_eq!(rt.state.active_space, 1, "selecting Figma switches to Work space");
    assert_eq!(rt.state.bar.page, "Figma");
    assert_eq!(rt.state.bar.host, "figma.com");
    let fpc = hero::page_content(&rt.state.bar.page, &rt.state.bar.host);
    assert!(!fpc.summary.contains("GNU"), "Figma page has its own content");
}

/// Every demo tab, pinned tile and history item has dedicated content (no GNU bleed).
#[test]
fn every_demo_page_has_non_gnu_or_matching_content() {
    let demo = hero::Demo::new();
    for sp in &demo.browser.spaces {
        for &id in sp.pinned.iter().chain(&sp.tabs) {
            let tab = demo.browser.tab(id).unwrap();
            let host = lointain_core::url::host(&tab.url).unwrap_or_default();
            let pc = hero::page_content(&tab.title, &host);
            if !tab.title.contains("GNU") {
                assert!(!pc.summary.contains("GNU"), "{} leaked GNU copy", tab.title);
            }
        }
    }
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
        let (changed, moving, wait, _) = s.bar.tick(t, &s.demo, &look);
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
    let (changed, moving, wait, picked) = s.bar.tick(1.0, &s.demo, &look);
    assert!(!changed && !moving && wait.is_none() && picked.is_none(), "no frames asked for");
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

/// Interactive Air swatches and transparency controls change the rendered window frame fill
/// (both tint colour and glass alpha) and keep Work's own tabs distinct from Personal's.
#[test]
fn space_colour_and_transparency_controls_switch_cleanly() {
    let mut solid = State::new();
    solid.select_glass(0);
    let mut high = State::new();
    high.select_glass(3);
    assert!((solid.frame_fill().a - 1.0).abs() < 1e-4, "none transparency is opaque");
    assert!((high.frame_fill().a - 0.35).abs() < 1e-4, "high transparency is 65% glass");

    let mut work = State::new();
    work.select_browser_space(1);
    assert_ne!(work.frame_fill(), solid.frame_fill(), "switching space changes frame fill");
    assert_eq!(work.bar.page, "Air Redesign", "Work has its own active tab");
    assert_ne!(work.demo.browser.spaces[0].tabs, work.demo.browser.spaces[1].tabs);

    // Wrapping stays in bounds.
    work.select_space(99);
    work.select_glass(99);
    assert!(work.space_idx < work.look.t.spaces.len());
    assert!(work.glass_idx < lointain_core::config::TRANSPARENCY.len());

    // Named scenes run cleanly and keep the same element tree.
    let base = paths(&page(1200.0));
    for (_, setup) in SCENES {
        let mut st = State::new();
        setup(&mut st);
        assert_eq!(paths(&page_with(1200.0, st)), base);
    }
}

/// The favicon repeats the app icon's numbers: a change to the icon's shape or ink must reach it
/// (and `horizon_mark` and `.brand::before`, which draw the same mark).
#[test]
fn the_favicon_is_the_app_icon() {
    let icon = include_str!("../../scripts/icon.swift");
    let index = include_str!("../index.html");
    assert!(icon.contains("let d = 480 * u") && icon.contains("d * 1.5 / 20.16") && icon.contains("hex(0x171717)"));
    // In the icon's 1024 grid: a 480 ring, its stroke 480 * 1.5 / 20.16.
    assert!(index.contains("r='222.14'") && index.contains("stroke-width='35.71'") && index.contains("%23171717"));
    assert!(index.contains("M272 512A240 240 0 0 0 752 512Z"));
}
