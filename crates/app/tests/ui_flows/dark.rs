//! Lointain in the dark: every screen is readable in every Space's colour, none of it wears Private
//! browsing's violet, and it turns with the Mac.

use lointain::state::State;
use lointain::{INITIAL, SCENES, spec};
use lointain_core::SpaceColor;
use lointain_core::theme::Theme;
use lointain_ui::wcag::{blend, wcag_contrast};
use rune::{App, Color, Env, Runtime};

/// The palette's hues, then colours that are hard to read on or to tell apart.
const COLOURS: [&str; 12] =
    ["#8FB3E6", "#E7A3B1", "#8CCB9B", "#E2C27F", "#B9A3E3", "#B8B3A8", "#C8C8C8", "#FF0000", "#FFFF00", "#000000", "#FFFFFF", "#1BA39C"];

/// Violets that are not Lointain's: sites, folders and other browsers keep their own
/// colours, and one scene is of a person who picks a violet.
const THEIRS: [&str; 6] = ["#BCA0EF", "#8D59DF", "#5B4D8A", "#7973CA", "#B9A3E3", "#BEAAE5"];

/// In place of a colour: private browsing, which has its own.
const PRIVATE: &str = "private";

fn dark(name: &str, colour: &str, theme: Option<Theme>) -> Option<Runtime<State>> {
    let mut s = State::demo();
    SCENES.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no scene {name}")).1(&mut s);
    if s.b.in_private() != (colour == PRIVATE) {
        return None;
    }
    let _ = s.set_setting("pages.scheme", lointain_core::config_edit::TomlValue::Str("dark".into()));
    if colour != PRIVATE {
        s.b.set_color(s.b.active_space, SpaceColor::Own(colour.into())).unwrap();
    }
    if let Some(t) = theme {
        s.theme = t;
    }
    INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    rt.frame(0.5);
    Some(rt)
}

/// `fg` over `bg` as the screen mixes them, in sRGB: `blend` mixes light, which makes a pale wash on
/// a nearly black ground twice as light as it is drawn. The Spaces are held to the stricter `blend`.
fn drawn(fg: Color, bg: Color) -> Color {
    let mix = |f: f32, b: f32| rune::color::srgb_decode(rune::color::srgb_encode(f) * fg.a + rune::color::srgb_encode(b) * (1.0 - fg.a));
    Color { r: mix(fg.r, bg.r), g: mix(fg.g, bg.g), b: mix(fg.b, bg.b), a: 1.0 }
}

/// The words that can't be read (under 4.5:1 over all that is drawn before them where they stand),
/// and what is violet.
fn faults(rt: &Runtime<State>) -> (Vec<String>, Vec<String>) {
    let all = rt.elements();
    let blend = if rt.state.b.in_private() { drawn } else { blend };
    let faded = |c: Color, by: f32| c.alpha(c.a * by);
    let (mut unread, mut violet) = (vec![], vec![]);
    for (n, e) in all.iter().enumerate() {
        if e.exiting || e.rect[2] <= 0.0 {
            continue;
        }
        let shown = e.opacity * e.layer_opacity;
        for c in [e.effective_fill, e.text_color].into_iter().flatten().filter(|c| c.a * shown > 0.03) {
            let [_, a, b, ..] = c.alpha(1.0).to_oklab();
            let hue = b.atan2(a).to_degrees().rem_euclid(360.0);
            if a.hypot(b) > 0.018 && (278.0..312.0).contains(&hue) && !THEIRS.contains(&&c.hex().to_uppercase()[..7]) {
                violet.push(format!("{} {}", c.hex(), e.path));
            }
        }
        let (Some(words), Some(ink)) = (e.text.as_deref().map(str::trim).filter(|w| !w.is_empty()), e.text_color) else { continue };
        // A white letter on a site's own colour is the same in the light. The row a held tab left is
        // faded while the tab itself is in the hand.
        if e.disabled || ink == Color::WHITE || shown < 0.98 && rt.state.drag.is_some() || shown < 0.05 {
            continue;
        }
        let at = [e.rect[0] + e.rect[2].min(30.0) / 2.0, e.rect[1] + e.rect[3] / 2.0];
        let on = all[..n].iter().filter(|b| b.rect[0] <= at[0] && at[0] <= b.rect[0] + b.rect[2] && b.rect[1] <= at[1] && at[1] <= b.rect[1] + b.rect[3]);
        let ground = on.filter_map(|b| b.effective_fill.map(|c| faded(c, b.opacity * b.layer_opacity))).fold(Color::BLACK, |under, c| blend(c, under));
        let ratio = wcag_contrast(blend(faded(ink, shown), ground), ground);
        // What is set aside on purpose, or on its way in, is faded, and still has to be read.
        if ratio < if shown < 0.98 { 4.2 } else { 4.5 } {
            unread.push(format!("{ratio:.2} “{words}” {}", e.path));
        }
    }
    (unread, violet)
}

/// Every scene of the browser, each in the next of the twelve colours, and the main ones in all.
#[test]
fn every_screen_reads_in_every_colour() {
    let mut wrong = vec![];
    let main = ["dark-sidebar", "dark-start", "dark-history", "dark-bar", "dark-menu", "dark-settings", "dark-downloads", "dark-agent-card", "dark-welcome", "history-select", "site-info-insecure", "sleeping-tabs-preview", "hover-preview-kept"];
    let each = SCENES.iter().enumerate().map(|(i, (name, _))| (*name, COLOURS[i % COLOURS.len()]));
    let private = SCENES.iter().map(|(name, _)| (*name, PRIVATE));
    let all = main.iter().flat_map(|name| COLOURS.iter().map(move |c| (*name, *c)));
    for (name, colour) in each.chain(private).chain(all) {
        if let Some(rt) = dark(name, colour, None) {
            wrong.extend(faults(&rt).0.into_iter().map(|w| format!("{name} in {colour}: {w}")));
        }
    }
    assert!(wrong.is_empty(), "words too faint in the dark:\n  {}", wrong.join("\n  "));
}

/// In a green Space nothing of Lointain's own is violet: that says private browsing.
#[test]
fn no_screen_wears_private_browsings_violet() {
    let mut wrong = vec![];
    for (name, _) in SCENES {
        if let Some(rt) = dark(name, "#8CCB9B", None) {
            // A private window that is open elsewhere has its mask in the sidebar's foot and the strip.
            let theirs = rt.state.b.private_space().is_some();
            wrong.extend(faults(&rt).1.into_iter().filter(|w| !theirs || !(w.contains("space-") || w.contains("private-"))).map(|w| format!("{name}: {w}")));
        }
    }
    assert!(wrong.is_empty(), "violet in the dark:\n  {}", wrong.join("\n  "));
}

/// The two tests above can fail: faint words and one violet card are both found.
#[test]
fn the_checks_find_a_planted_fault() {
    let faint = Theme::dark_theme().with_own("muted_foreground", "#6A6A70");
    let (unread, violet) = faults(&dark("dark-bar", "#8CCB9B", Some(faint)).unwrap());
    assert!(!unread.is_empty() && violet.is_empty(), "{unread:?} {violet:?}");
    let lilac = Theme::dark_theme().with_own("border", "#B8A6FF80").with_own("foreground", "#ECE0FF");
    assert!(!faults(&dark("dark-bar", "#8CCB9B", Some(lilac)).unwrap()).1.is_empty());
}

/// Switching dynamically between Light and Dark while overlays or native screens are open keeps
/// overlays mounted, updates their look cleanly, and satisfies state invariants + dark readability.
#[test]
fn dynamic_light_dark_switching_with_open_overlays_stays_valid_and_readable() {
    use lointain::state::BarMode;
    use lointain_core::config_edit::TomlValue;
    use rune::Tx;

    for overlay in ["bar", "confirm", "tab_menu", "downloads_drawer", "settings", "history"] {
        let mut s = State::demo();
        let _ = s.set_setting("pages.scheme", TomlValue::Str("light".into()));
        s.bar_inline = true;
        INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(spec()).headless_runtime((1320.0, 860.0), Env::new(false, 1.0));
        rt.set_system_reduced_motion(true);
        rt.frame(0.0);
        rt.frame(0.5);

        let sp = rt.state.b.active_space;
        let tab = rt.state.b.current().active.unwrap();
        let mut tx = Tx::default();
        match overlay {
            "bar" => rt.state.open_bar(BarMode::NewTab, &mut tx),
            "confirm" => {
                let _ = rt.state.open_archive_space_popup(sp, None, &mut tx);
            }
            "tab_menu" => {
                rt.state.open_tab_menu_at(tab, lointain::tab_menu::Section::Root, [10.0, 120.0, 200.0, 32.0], format!("tab-{}", tab.0), true);
            }
            "downloads_drawer" => rt.state.open_downloads_drawer(&mut tx),
            "settings" => rt.state.open_settings(),
            "history" => {
                rt.state.open_history();
            }
            _ => unreachable!(),
        }
        rt.frame(0.1);

        // Switch Light -> Dark -> Light -> Dark dynamically while the overlay stays open.
        for (scheme, want_dark) in [("dark", true), ("light", false), ("dark", true)] {
            let _ = rt.state.set_setting("pages.scheme", TomlValue::Str(scheme.into()));
            rt.frame(0.0);
            rt.frame(0.2);
            assert_eq!(rt.state.theme.dark(), want_dark, "{overlay}: theme.dark() after switching to {scheme}");
            assert!(rt.state.b.check().is_empty(), "{overlay} ({scheme}): model invariants");
        }
        match overlay {
            "bar" => assert!(rt.state.bar.open),
            "confirm" => assert!(rt.state.confirm.is_some()),
            "tab_menu" => assert!(rt.state.tab_menu.is_some()),
            "downloads_drawer" => assert!(rt.state.downloads_drawer.open),
            "settings" | "history" => assert!(rt.state.b.current().active.is_some()),
            _ => unreachable!(),
        }
        let (unread, _) = faults(&rt);
        assert!(unread.is_empty(), "{overlay}: unreadable text after Light -> Dark switch:\n  {}", unread.join("\n  "));
    }
}
