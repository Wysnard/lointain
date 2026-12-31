//! What each component does when it is used, one test for each, named for its page: `text-field` is
//! `text_field`. They press and type in the page's own preview, so they need no app of their own.
//! `every_component_has_its_behaviour_test` fails on a page without one. What a component does in
//! the browser (which tab opens, what is saved) is `ui_flows`' to test, not this file's.

use lointain_core::theme::{self, Theme};
use lointain_ui::Look;
use lointain_ui::button::Button;
use lointain_ui::dialog::Dialog;
use rune::{App, AppSpec, ElementInfo, Env, GesturePhase, Key, KeyEvent, Mods, Runtime, WheelEvent, el};

use crate::play::RUST;
use crate::{Docs, app, live_bar, pages};

/// Only drawn: nothing in them answers a press or a key by itself. A tab row's and a tile's presses
/// are tested where they work, in `sidebar`.
const STILL: &[&str] = &["badge", "divider", "dot", "key-cap", "space-dot", "tab-row", "tile"];

#[test]
fn every_component_has_its_behaviour_test() {
    let src = include_str!("behaviour.rs");
    for p in pages::ALL.iter().filter(|p| p.sections.is_none()) {
        let name = p.slug.replace('-', "_");
        let tested = src.contains(&format!("#[test]\nfn {name}() {{"));
        let still = STILL.contains(&p.slug);
        assert!(tested || still, "{} has no behaviour test: add `fn {name}()` to crates/docs/src/behaviour.rs, which presses it and types in it (or list it in STILL, if it is only drawn)", p.slug);
        assert!(!(tested && still), "{} has a behaviour test: take it out of STILL", p.slug);
    }
    for slug in STILL {
        assert!(pages::ALL.iter().any(|p| p.slug == *slug), "STILL names {slug}, which has no page");
    }
}

// ---- Helpers ------------------------------------------------------------------------------------

/// The page of `slug`, drawn.
fn open(slug: &str) -> Runtime<Docs> {
    let mut rt = app().headless_runtime((1200.0, 4000.0), Env::new(false, 1.0));
    rt.state.turn_to(slug);
    rt.frame(1.0);
    rt.frame(1.0);
    rt
}

fn press(rt: &mut Runtime<Docs>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(1.0);
    rt.frame(1.0);
}

fn click(rt: &mut Runtime<Docs>, key: &str) {
    rt.click(key);
    rt.frame(1.0);
}

/// Clicks `(px, py)` with a frame stepped between `pointer_down` and `pointer_up`, asserting
/// `key` is focused both while the pointer is held (catching `pointer_down` blur → `pointer_up`
/// refocus flicker) and after release.
fn click_holds_focus(rt: &mut Runtime<Docs>, key: &str, px: f32, py: f32, why: &str) {
    rt.pointer_move(px, py);
    rt.pointer_down(px, py);
    rt.frame(1.0 / 60.0);
    assert!(at(rt, key).focused, "{key} lost or did not take focus on pointer_down ({why})");
    rt.pointer_up(px, py);
    rt.frame(1.0 / 60.0);
    assert!(at(rt, key).focused, "{key} lost focus on pointer_up ({why})");
}

/// A click in the preview on what a screen reader calls `name`, for what has no key of its own.
fn click_named(rt: &mut Runtime<Docs>, name: &str) {
    let all = rt.elements();
    let found = all.iter().find(|e| !e.exiting && e.focusable && e.path.contains("play-frame") && e.label.as_deref() == Some(name)).unwrap_or_else(|| panic!("nothing to press is called {name}"));
    let [x, y, w, h] = found.rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0);
}

/// What shows under `key` now.
fn at(rt: &Runtime<Docs>, key: &str) -> ElementInfo {
    rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} does not show"))
}

fn space() -> Key {
    Key::Text(" ".into())
}

/// `play-live` counts a click, Return and Space, and nothing at all once it is disabled.
fn pressed_every_way(rt: &mut Runtime<Docs>) {
    click(rt, "play-live");
    assert_eq!(rt.state.play.presses, 1, "a click");
    press(rt, Key::Enter);
    assert_eq!(rt.state.play.presses, 2, "Return, after the click gave it the keys");
    press(rt, space());
    assert_eq!(rt.state.play.presses, 3, "Space");
    click(rt, "play-disabled");
    click(rt, "play-live");
    assert_eq!(rt.state.play.presses, 3, "disabled, a click does nothing");
    assert!(!at(rt, "play-live").focusable, "disabled, the keys can't reach it");
}

/// `play-live` goes on and off by a click, Return and Space, is drawn so, and stays as it is
/// once it is disabled.
fn flips_every_way(rt: &mut Runtime<Docs>) {
    let look = |rt: &Runtime<Docs>| at(rt, "play-live").fill;
    let off = look(rt);
    click(rt, "play-live");
    assert!(rt.state.play.on, "a click");
    assert_ne!(look(rt), off, "it is drawn as on");
    press(rt, Key::Enter);
    assert!(!rt.state.play.on, "Return");
    assert_eq!(look(rt), off, "and as off again");
    press(rt, space());
    assert!(rt.state.play.on, "Space");
    click(rt, "play-disabled");
    click(rt, "play-live");
    assert!(rt.state.play.on, "disabled, a click does nothing");
}

// ---- Actions ------------------------------------------------------------------------------------

#[test]
fn button() {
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
}

/// A change that writes several lines of the code lights them all, and nothing else.
#[test]
fn a_change_lights_the_code_it_wrote() {
    let mut rt = open("button");
    assert!(rt.state.play.lit.is_empty(), "nothing has changed yet");
    click(&mut rt, "play-destructive");
    let code = at(&rt, "play-code").text.unwrap();
    let lit: Vec<&str> = rt.state.play.lit.iter().map(|n| code.lines().nth(n - 1).unwrap().trim()).collect();
    assert_eq!(lit, ["Button::new(l, \"Delete\")", ".danger()"]);
    click(&mut rt, "play-size-large");
    let code = at(&rt, "play-code").text.unwrap();
    assert_eq!(rt.state.play.lit.iter().map(|n| code.lines().nth(n - 1).unwrap().trim()).collect::<Vec<_>>(), [".large()"]);
}

#[test]
fn icon_button() {
    let mut rt = open("icon-button");
    assert_eq!(at(&rt, "play-live").label.as_deref(), Some("Reload"), "an icon alone has a name");
    pressed_every_way(&mut rt);
}

#[test]
fn window_buttons() {
    let mut rt = open("window-buttons");
    // The examples further down draw them too, so they are found by where the page's own are.
    let three = |rt: &Runtime<Docs>| {
        let [x, y, w, h] = at(rt, "play-live").rect;
        let mut own: Vec<_> = rt.elements().into_iter().filter(|e| e.role == "button" && e.rect[0] >= x && e.rect[0] < x + w && e.rect[1] >= y && e.rect[1] < y + h).collect();
        own.sort_by(|a, b| a.rect[0].total_cmp(&b.rect[0]));
        own
    };
    let names: Vec<_> = three(&rt).into_iter().filter_map(|e| e.label).collect();
    assert_eq!(names, ["Close window", "Minimize window", "Exit full screen"], "each says what it does");
    for (i, presses) in [(0, 1), (1, 1), (2, 2)] {
        let [x, y, w, h] = three(&rt)[i].rect;
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0);
        assert_eq!(rt.state.play.presses, presses, "{}: there is no minimizing in full screen", names[i]);
    }
    let large = three(&rt)[0].rect[2];
    click(&mut rt, "play-small");
    assert!(three(&rt)[0].rect[2] < large, "small is smaller");
}

// ---- Inputs -------------------------------------------------------------------------------------

#[test]
fn switch() {
    flips_every_way(&mut open("switch"));
}

#[test]
fn checkbox() {
    flips_every_way(&mut open("checkbox"));
}

#[test]
fn segmented_control() {
    let mut rt = open("segmented-control");
    click(&mut rt, "play-4 options");
    click(&mut rt, "play-live-medium");
    assert_eq!(rt.state.play.side, "medium");
    press(&mut rt, Key::Right);
    assert_eq!(rt.state.play.side, "high");
    press(&mut rt, Key::Right);
    assert_eq!(rt.state.play.side, "none", "past the last is the first");
    press(&mut rt, Key::Left);
    assert_eq!(rt.state.play.side, "high", "and back: the keys follow the choice");
    click(&mut rt, "play-icons");
    assert_eq!(at(&rt, "play-live-low").label.as_deref(), Some("Low"), "an icon has its word for a screen reader");
    click(&mut rt, "play-live-low");
    press(&mut rt, Key::Left);
    press(&mut rt, Key::Left);
    assert_eq!(rt.state.play.side, "high", "with icons, the mouse and the keys do the same");
    click(&mut rt, "play-disabled");
    click(&mut rt, "play-live-low");
    assert_eq!(rt.state.play.side, "high", "disabled, a click does nothing");
}

#[test]
fn dropdown() {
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

    // Each key goes on from the option the last one came to, and the menu opens on the picked one.
    for (keys, to) in [(&[Key::Up, Key::Up][..], "home"), (&[Key::Up], "work"), (&[Key::Down, Key::Down], "reading"), (&[Key::End], "trips")] {
        press(&mut rt, Key::Down);
        keys.iter().for_each(|key| press(&mut rt, key.clone()));
        press(&mut rt, Key::Enter);
        rt.frame(1.0);
        assert_eq!((rt.state.space.as_str(), rt.state.menu.is("space")), (to, false));
    }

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

#[test]
fn text_field() {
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
    // A click anywhere in the box gives it the keys on pointer_down (edges, padding, and leading
    // icon) and repeated clicks never blur it.
    let frame_of = |rt: &Runtime<Docs>, key: &str| {
        let [x, y, w, h] = at(rt, key).rect;
        let holds = |r: &[f32; 4]| r[0] < x - 4.0 && r[1] <= y + 0.5 && r[0] + r[2] > x + w + 4.0 && r[1] + r[3] >= y + h - 0.5;
        rt.elements().into_iter().filter(|e| e.border_color.is_some()).map(|e| e.rect).filter(holds).min_by(|a, b| (a[2] * a[3]).total_cmp(&(b[2] * b[3]))).expect("its box")
    };
    let [x, y, w, h] = frame_of(&rt, "name");
    for (px, py) in [(x + 3.0, y + 3.0), (x + w - 3.0, y + h - 3.0), (x + w / 2.0, y + h - 5.0), (x + 3.0, y + h / 2.0), (x + w / 2.0, y + h / 2.0)] {
        rt.click("name-off");
        rt.frame(1.0);
        let at_pt = format!("at {px},{py} of {:?}", [x, y, w, h]);
        click_holds_focus(&mut rt, "name", px, py, &format!("first click {at_pt}"));
        click_holds_focus(&mut rt, "name", px, py, &format!("re-click {at_pt}"));
    }
    // A leading icon routes into the field, and a trailing button keeps its own press.
    let [fx, fy, fw, fh] = frame_of(&rt, "find");
    rt.click("name-off");
    rt.frame(1.0);
    rt.pointer_move(fx + 10.0, fy + fh / 2.0);
    rt.pointer_down(fx + 10.0, fy + fh / 2.0);
    rt.frame(1.0 / 60.0);
    assert!(at(&rt, "find").focused, "clicking the leading icon focuses the field on down");
    rt.pointer_up(fx + 10.0, fy + fh / 2.0);
    rt.frame(1.0 / 60.0);
    let clear = rt.elements().into_iter().find(|e| e.label.as_deref() == Some("Clear search")).expect("clear button").rect;
    let (cx, cy) = (clear[0] + clear[2] / 2.0, clear[1] + clear[3] / 2.0);
    rt.pointer_move(cx, cy);
    rt.pointer_down(cx, cy);
    rt.pointer_up(cx, cy);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.find.text.is_empty(), "trailing clear button still clears the field (box {fx},{fy},{fw},{fh})");
}

#[test]
fn text_area() {
    let mut rt = app().headless_runtime((1200.0, 4000.0), Env::new(false, 1.0));
    rt.state.turn_to("text-area");
    rt.frame(1.0);
    // Disabled cannot be focused or typed into.
    rt.click("note-off");
    rt.frame(1.0);
    "!".chars().for_each(|c| press(&mut rt, Key::Text(c.to_string())));
    assert_eq!(rt.state.fixed_note.text, "");
    // A click anywhere in the box (edges, padding, empty lines) focuses on pointer-down and
    // repeated clicks never blur it.
    let frame_of = |rt: &Runtime<Docs>, key: &str| {
        let [x, y, w, h] = at(rt, key).rect;
        let holds = |r: &[f32; 4]| r[0] < x - 4.0 && r[1] <= y + 0.5 && r[0] + r[2] > x + w + 4.0 && r[1] + r[3] >= y + h - 0.5;
        rt.elements().into_iter().filter(|e| e.border_color.is_some()).map(|e| e.rect).filter(holds).min_by(|a, b| (a[2] * a[3]).total_cmp(&(b[2] * b[3]))).expect("its box")
    };
    let [x, y, w, h] = frame_of(&rt, "plain-note");
    for (px, py) in [(x + 3.0, y + 3.0), (x + w - 3.0, y + h - 3.0), (x + w / 2.0, y + h - 5.0), (x + 3.0, y + h / 2.0), (x + w / 2.0, y + h / 2.0)] {
        rt.click("note-off");
        rt.frame(1.0);
        let at_pt = format!("at {px},{py} of {:?}", [x, y, w, h]);
        click_holds_focus(&mut rt, "plain-note", px, py, &format!("first click {at_pt}"));
        click_holds_focus(&mut rt, "plain-note", px, py, &format!("re-click {at_pt}"));
    }
    // Return starts a new line, and what is typed grows then scrolls inside the box.
    rt.click("plain-note");
    rt.frame(1.0);
    for n in 0..9 {
        press(&mut rt, Key::Text(n.to_string()));
        press(&mut rt, Key::Enter);
    }
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.note.text.lines().count(), 9);
    let (all, scroll) = (at(&rt, "plain-note").rect, rt.elements().into_iter().filter(|e| e.key.as_deref() == Some("scroll")).map(|e| e.rect).next().expect("it scrolls"));
    assert!(all[3] > scroll[3] && all[1] < scroll[1] && all[1] + all[3] <= scroll[1] + scroll[3] + 1.0, "its last line is in view: {all:?} in {scroll:?}");
}

#[test]
fn color_picker() {
    let mut rt = open("color-picker");
    let hex = |rt: &Runtime<Docs>| rt.state.play.colour.hex().to_string();
    let hold = |rt: &mut Runtime<Docs>, key: &str, x: f32, y: f32| {
        let [left, top, w, h] = at(rt, key).rect;
        let (x, y) = (left + w * x, top + h * y);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.frame(1.0);
        (x, y)
    };
    // A press takes the handle there, and a drag past the end stops at it.
    let (x, y) = hold(&mut rt, "play-live-hue", 0.5, 0.5);
    assert!((rt.state.play.colour.hue() - 180.0).abs() < 1.0, "the middle of the slider");
    assert_eq!(rt.state.play.colour.typed.text, hex(&rt), "the text field follows");
    rt.pointer_move(x + 900.0, y);
    rt.pointer_up(x + 900.0, y);
    rt.frame(1.0);
    assert_eq!(rt.state.play.colour.hue(), 360.0);
    // The drag gave it the keys.
    for (key, hue) in [(Key::Home, 0.0), (Key::Right, 3.0), (Key::PageUp, 33.0), (Key::Left, 30.0), (Key::PageDown, 0.0), (Key::End, 360.0)] {
        press(&mut rt, key.clone());
        assert_eq!(rt.state.play.colour.hue(), hue, "{key:?}");
    }
    assert_eq!((at(&rt, "play-live-hue").label.as_deref(), at(&rt, "play-live-hue").role), (Some("Hue"), "slider"));

    // Typing: it counts once it is a colour, and is only kept by Return or Apply.
    let retype = |rt: &mut Runtime<Docs>, words: &str| {
        rt.state.play.colour.typed = rune::TextEdit::new("");
        click(rt, "play-live-hex-input");
        words.chars().for_each(|c| press(rt, Key::Text(c.to_string())));
    };
    let before = hex(&rt);
    retype(&mut rt, "#f2");
    assert_eq!(hex(&rt), before, "half a code changes nothing");
    press(&mut rt, Key::Enter);
    assert!(rt.state.play.colour.error && rt.state.play.kept.is_empty());
    assert_eq!(at(&rt, "play-live-error").text.as_deref(), Some("Enter 3 or 6 hex digits."));
    press(&mut rt, Key::Text("a".into()));
    assert_eq!((hex(&rt).as_str(), rt.state.play.colour.error), ("#FF22AA", false), "whole, it counts at once");
    assert!(rt.state.play.kept.is_empty(), "but is only tried");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.play.kept, "#FF22AA", "Return keeps it");
    retype(&mut rt, "8CCB9B");
    click(&mut rt, "play-live-apply");
    assert_eq!(rt.state.play.kept, "#8CCB9B", "and so does the button");

    // Escape reaches the caller from each of its parts.
    for part in ["hue", "hex-input"] {
        rt.state.play.colour.set("#FF22AA");
        rt.frame(1.0);
        click(&mut rt, &format!("play-live-{part}"));
        assert_ne!(hex(&rt), "#C8C8C8");
        press(&mut rt, Key::Escape);
        assert_eq!(hex(&rt), "#C8C8C8", "{part}");
    }

    click(&mut rt, "play-disabled");
    for part in ["hue", "hex-input", "apply"] {
        click(&mut rt, &format!("play-live-{part}"));
        press(&mut rt, Key::Right);
        press(&mut rt, Key::Text("a".into()));
        assert_eq!((hex(&rt).as_str(), rt.state.play.kept.as_str()), ("#C8C8C8", "#8CCB9B"), "disabled, {part} does nothing");
        assert!(!at(&rt, &format!("play-live-{part}")).focusable, "{part}");
    }
}

#[test]
fn swatch() {
    let mut rt = open("swatch");
    let ring = |rt: &Runtime<Docs>, key: &str| at(rt, key).border_color.is_some_and(|c| c.a > 0.5);
    click(&mut rt, "play-live-pink");
    assert_eq!(rt.state.play.side, "pink");
    assert_eq!((ring(&rt, "play-live-pink"), ring(&rt, "play-live-blue")), (true, false), "a ring on the one picked");
    for key in [Key::Enter, space()] {
        rt.state.play.side = "blue";
        press(&mut rt, key);
        assert_eq!(rt.state.play.side, "pink", "Return and Space, after the click gave it the keys");
    }
    click(&mut rt, "play-live-any");
    assert_eq!(rt.state.play.side, "any");
    click(&mut rt, "play-named");
    click(&mut rt, "play-live-green");
    assert_eq!(rt.state.play.side, "green", "with its name, too");
}

// ---- Holding other components -------------------------------------------------------------------

#[test]
fn card() {
    let mut rt = open("card");
    click(&mut rt, "play-live");
    assert!(rt.state.play.on, "a control in it works");
    click_named(&mut rt, "Run again");
    assert_eq!(rt.state.play.presses, 1);
    click(&mut rt, "play-list");
    click(&mut rt, "play-live");
    assert!(!rt.state.play.on, "and as a list");
}

#[test]
fn control_row() {
    let mut rt = open("control-row");
    click(&mut rt, "play-live");
    assert!(rt.state.play.on);
    click(&mut rt, "play-stacked");
    click(&mut rt, "play-live");
    assert!(!rt.state.play.on, "with the control under the words");
}

#[test]
fn empty_state() {
    let mut rt = open("empty-state");
    click(&mut rt, "play-live");
    assert_eq!(rt.state.play.presses, 1);
}

/// Answers the one thing waiting for the clipboard, and says what it was.
fn copied(rt: &mut Runtime<Docs>, taken: bool) -> Option<String> {
    let write = rt.take_copy_request()?;
    let words = write.content().text().to_string();
    rt.complete_copy(write.id().unwrap(), if taken { Ok(()) } else { Err(rune::CopyError::Failed("no".into())) });
    rt.frame(1.0);
    rt.frame(1.0);
    Some(words)
}

#[test]
fn code_block() {
    let mut rt = open("code-block");
    let shown = |rt: &Runtime<Docs>| at(rt, "play-live-code").text.unwrap();
    let said = |rt: &Runtime<Docs>| at(rt, "play-live-copy").label.unwrap();
    assert_eq!(shown(&rt), RUST);

    // Folded, it shows whole lines from the start, and Copy still takes all of it.
    click(&mut rt, "play-folded");
    assert_eq!(shown(&rt), RUST.lines().take(3).collect::<Vec<_>>().join("\n"));
    click(&mut rt, "play-live-copy");
    assert_eq!(copied(&mut rt, false).as_deref(), Some(RUST), "a click");
    assert_eq!(said(&rt), "Copy tabs.rs", "the clipboard said no, so it is not copied");
    press(&mut rt, Key::Enter);
    assert_eq!(copied(&mut rt, true).as_deref(), Some(RUST), "Return");
    assert_eq!(said(&rt), "Copied tabs.rs");
    press(&mut rt, space());
    assert_eq!(copied(&mut rt, true).as_deref(), Some(RUST), "Space");

    // The button under it opens and folds it.
    assert_eq!(at(&rt, "play-live-more").label.as_deref(), Some("Show all 7 lines"));
    click(&mut rt, "play-live-more");
    assert_eq!(shown(&rt), RUST);
    click(&mut rt, "play-live-copy");
    assert_eq!(copied(&mut rt, true).as_deref(), Some(RUST), "open, the same");
    click(&mut rt, "play-live-more");
    click(&mut rt, "play-live-more");
    press(&mut rt, Key::Enter);
    assert_eq!(shown(&rt).lines().count(), 3, "Return folds it again");
    click(&mut rt, "play-folded");

    // The numbers and the lit line are on their lines: each line is a seventh of the code.
    click(&mut rt, "play-numbers");
    let ([_, y, _, h], [_, ny, _, nh], [_, top, _, band]) = (at(&rt, "play-live-code").rect, at(&rt, "play-live-numbers").rect, at(&rt, "play-live-lit-4").rect);
    assert_eq!((ny, nh), (y, h), "as many numbers as lines, from the first");
    assert!((top - (y + h / 7.0 * 3.0)).abs() < 0.5 && (band - h / 7.0).abs() < 0.5, "line 4 is lit: {top}, {band} in {y}, {h}");
    click(&mut rt, "play-folded");
    assert!(!rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some("play-live-lit-4")), "a line that is folded away is not lit");

    // The line of code that a switch wrote is lit, and none when it took one away.
    click(&mut rt, "play-folded");
    let lit = |rt: &Runtime<Docs>| rt.elements().iter().find(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("play-lit-"))).and_then(|e| e.key.clone());
    assert_eq!(lit(&rt), None, "a line went away");
    click(&mut rt, "play-folded");
    let line = at(&rt, "play-code").text.unwrap().lines().position(|l| l.contains(".fold(")).unwrap() + 1;
    assert_eq!(lit(&rt), Some(format!("play-lit-{line}")));

    // Another language, and no Copy button once it has none.
    click(&mut rt, "play-language-toml");
    assert!(shown(&rt).starts_with("# How long"));
    click(&mut rt, "play-copy button");
    assert!(!rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some("play-live-copy")));
}

// ---- Over the page ------------------------------------------------------------------------------

#[test]
fn popover() {
    let mut rt = open("popover");
    click(&mut rt, "play-less");
    assert_eq!(rt.state.play.presses, 0, "nothing under 100%");
    click(&mut rt, "play-live");
    click(&mut rt, "play-live");
    click(&mut rt, "play-less");
    assert_eq!(at(&rt, "play-said").text.as_deref(), Some("110%"), "its buttons work");
}

#[test]
fn menu() {
    let mut rt = open("menu");
    pressed_every_way(&mut rt);
    click_named(&mut rt, "Copy link");
    assert_eq!(rt.state.play.presses, 4, "the other row still works");
}

#[test]
fn right_click_menu() {
    let mut rt = open("right-click-menu");
    let held = |rt: &Runtime<Docs>| rt.elements().iter().any(|e| e.key.as_deref() == Some("play-menu") && !e.exiting);
    let start = |rt: &mut Runtime<Docs>| {
        click(rt, "play-live");
        assert!(held(rt), "it opens");
    };
    // The keys are its own from the start: the second is one Down past the first.
    start(&mut rt);
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Enter);
    assert_eq!((rt.state.play.presses, held(&rt)), (1, false), "Return picks and closes");
    // A letter goes to the row that starts with it, Escape and a press elsewhere only close.
    start(&mut rt);
    press(&mut rt, Key::Text("r".into()));
    press(&mut rt, Key::Text(" ".into()));
    assert_eq!((rt.state.play.presses, held(&rt)), (2, false));
    start(&mut rt);
    press(&mut rt, Key::Escape);
    assert_eq!((rt.state.play.presses, held(&rt)), (2, false));
    start(&mut rt);
    rt.pointer_move(5.0, 900.0);
    rt.pointer_down(5.0, 900.0);
    rt.pointer_up(5.0, 900.0);
    rt.frame(1.0);
    assert_eq!((rt.state.play.presses, held(&rt)), (2, false));
    // A click runs a row, but one that is disabled, which the keys step over too.
    start(&mut rt);
    click(&mut rt, "play-menu-item-1");
    assert_eq!((rt.state.play.presses, held(&rt)), (3, false));
    click_named(&mut rt, "Row disabled");
    start(&mut rt);
    click(&mut rt, "play-menu-item-1");
    assert_eq!((rt.state.play.presses, held(&rt)), (3, true));
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Enter);
    assert_eq!((rt.state.play.presses, held(&rt)), (4, false));
}

#[test]
fn folder() {
    let mut rt = open("folder");
    let shown = |rt: &Runtime<Docs>| at(rt, "play-live").expanded;
    assert_eq!(shown(&rt), Some(false));
    click(&mut rt, "play-live");
    assert_eq!(shown(&rt), Some(true), "a press opens it");
    press(&mut rt, Key::Enter);
    assert_eq!(shown(&rt), Some(false), "and Return closes it");
}

#[test]
fn dialog() {
    let mut rt = open("dialog");
    click_named(&mut rt, "Cancel");
    click_named(&mut rt, "Let go");
    assert_eq!(rt.state.play.presses, 2, "both answers");

    // Over a page: a press outside the card closes it, and one on the card does not.
    #[derive(Default)]
    struct Asked {
        closed: u32,
        answered: u32,
        away: bool,
    }
    let spec = AppSpec::new("dialog", (600.0, 400.0), Asked::default, |s: &Asked, _| {
        if s.away {
            return el().w_full().h_full();
        }
        let t = Theme::default_theme();
        let l = Look::new(&t, t.space_color(theme::DEFAULT_SPACE_HUE));
        Dialog::new(&l, "ask", "Let go of Italy trip?")
            .actions([Button::new(&l, "Let go").primary().press(|s: &mut Asked, _| s.answered += 1).key("answer")])
            .over(|s: &mut Asked, _| s.closed += 1)
    });
    let mut rt = App::new(spec).headless_runtime((600.0, 400.0), Env::new(false, 1.0));
    rt.frame(1.0);
    rt.click("ask-title");
    assert_eq!((rt.state.closed, rt.state.answered), (0, 0), "a press on the card is not one on the page");
    rt.click("answer");
    assert_eq!((rt.state.closed, rt.state.answered), (0, 1), "an answer does not also close it as the page does");
    rt.pointer_move(5.0, 5.0);
    rt.pointer_down(5.0, 5.0);
    rt.pointer_up(5.0, 5.0);
    rt.frame(1.0);
    assert_eq!((rt.state.closed, rt.state.answered), (1, 1), "a press on the page closes it");
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0);
    assert_eq!((rt.state.closed, rt.state.answered), (2, 1), "Escape closes a modal Dialog::over");

    // Asked for, it is whole on its first frame and gone on the one that closes it.
    let away = |rt: &mut Runtime<Asked>, on: bool| {
        rt.update(|s, tx| {
            s.away = on;
            tx.animated();
        });
        rt.frame(1.0 / 60.0);
        rt.elements().into_iter().filter(|e| e.path.contains("ask-scrim") && e.opacity > 0.0).map(|e| e.opacity).collect::<Vec<_>>()
    };
    assert!(away(&mut rt, true).is_empty(), "nothing of it stays to fade");
    let back = away(&mut rt, false);
    assert!(!back.is_empty() && back.iter().all(|o| *o > 0.99), "{back:?}");
}

// ---- Messages -----------------------------------------------------------------------------------

#[test]
fn notice() {
    let mut rt = open("notice");
    click(&mut rt, "play-action");
    click_named(&mut rt, "Undo");
    assert_eq!(rt.state.play.presses, 1, "its action");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.play.presses, 2, "Return on its action");
    click_named(&mut rt, "Dismiss");
    assert_eq!(rt.state.play.presses, 3, "its cross");
}

#[test]
fn message() {
    let mut rt = open("message");
    click(&mut rt, "play-button");
    click_named(&mut rt, "Replace");
    assert_eq!(rt.state.play.presses, 1);
}

// ---- Lists --------------------------------------------------------------------------------------

#[test]
fn horizontal_list() {
    let mut rt = open("horizontal-list");
    let said = |rt: &Runtime<Docs>| at(rt, "play-said").text.unwrap_or_default();
    let rest = |rt: &mut Runtime<Docs>| (0..90).for_each(|_| _ = rt.frame(1.0 / 60.0));
    assert_eq!(said(&rt), "1 to 5 of 14");
    assert!(at(&rt, "play-list-prev").disabled && !at(&rt, "play-list-next").disabled);
    assert!(at(&rt, "play-dot-5").inert && !at(&rt, "play-dot-4").inert, "nothing reaches what is out of view");
    // An arrow shows the next full set, as far as there are items, by a click or by Return.
    click(&mut rt, "play-list-next");
    assert_eq!(said(&rt), "6 to 10 of 14");
    press(&mut rt, Key::Enter);
    assert_eq!(said(&rt), "10 to 14 of 14");
    press(&mut rt, Key::Enter);
    assert_eq!(said(&rt), "10 to 14 of 14", "spent, the arrow keeps the keys and does nothing");
    assert!(at(&rt, "play-list-next").disabled);
    click(&mut rt, "play-dot-12");
    assert_eq!(rt.state.play.presses, 12, "a click lands on the item under it");
    click(&mut rt, "play-list-prev");
    click(&mut rt, "play-list-prev");
    assert_eq!(said(&rt), "1 to 5 of 14");
    // A swipe carries the row point for point, then it rests on whole items.
    rest(&mut rt);
    let [x, y, w, h] = at(&rt, "play-dot-2").rect;
    let mut swipe = |dx: f32, phase| {
        rt.wheel_event(WheelEvent::new(dx, 0.0).precise(true).phase(phase).at(x + w / 2.0, y + h / 2.0));
        rt.frame(1.0 / 60.0);
        at(&rt, "play-dot-2").rect[0]
    };
    assert_eq!(swipe(-20.0, GesturePhase::Began), x - 20.0);
    assert_eq!(swipe(-13.0, GesturePhase::Moved), x - 33.0);
    swipe(0.0, GesturePhase::Ended);
    rest(&mut rt);
    assert_eq!(at(&rt, "play-dot-2").rect[0], x - 28.0);
    assert_eq!(said(&rt), "2 to 6 of 14");
    // Few enough to fit: a plain row.
    click(&mut rt, "play-few");
    assert_eq!(said(&rt), "All in view");
    assert!(!rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some("play-list-next")), "no arrows");
}

#[test]
fn result_row() {
    let mut rt = open("result-row");
    click(&mut rt, "play-live");
    assert_eq!(rt.state.play.presses, 1);
}

// ---- Put together -------------------------------------------------------------------------------

/// The rules are checked in `live_bar.rs`; here, that the keys and the pointer reach them.
#[test]
fn command_bar() {
    let mut rt = app().headless_runtime((1200.0, 6000.0), Env::new(false, 1.0));
    rt.state.turn_to("command-bar");
    rt.frame(1.0);
    let has = |rt: &Runtime<Docs>, words: &str| rt.elements().iter().any(|e| !e.exiting && e.path.contains("live-frame") && (e.text.as_deref() == Some(words) || e.label.as_deref() == Some(words)));
    rt.click("live-bar");
    rt.frame(1.0);
    // Clicking beside a row in the live bar must not blur on pointer_down before refocusing on pointer_up.
    let [bx, by, bw, bh] = at(&rt, "bar").rect;
    click_holds_focus(&mut rt, "live-bar", bx + bw - 6.0, by + bh - 6.0, "empty space in command bar");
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
    // Long words wrap and the field grows with them, and the agent's line says what it would get.
    let tall = |rt: &Runtime<Docs>| at(rt, "input-slot").rect[3];
    let one = tall(&rt);
    let task = "find a quiet hut near Tre Cime with a free bed on Saturday and tell me how long the walk up to it takes";
    task.chars().for_each(|c| press(&mut rt, Key::Text(c.to_string())));
    rt.frame(1.0);
    assert!(tall(&rt) > one && rt.elements().iter().any(|e| e.path.contains("live-agent") && e.text.as_deref() == Some(task)));
    press(&mut rt, Key::Escape);
    rt.frame(1.0);
    assert_eq!(tall(&rt), one);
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
    assert!(has(&rt, "Settings") && has(&rt, "GENERAL"), "Cancel goes back to the settings, as in the browser");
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
fn sidebar() {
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

/// The rules are checked in `live_pill.rs`; here, that the pointer and the keys reach them.
#[test]
fn agent_pill() {
    let mut rt = open("agent-pill");
    let has = |rt: &Runtime<Docs>, words: &str| rt.elements().iter().any(|e| !e.exiting && e.path.contains("pill-window") && e.text.as_deref() == Some(words));
    let tall = |rt: &Runtime<Docs>| at(rt, "pill-box").rect[3];
    let line = tall(&rt);
    assert!(has(&rt, "“Comparing three huts”"));
    click(&mut rt, "pill-next");
    click(&mut rt, "pill-next");
    assert!(has(&rt, "“Book Larch Hut for €148?”") && tall(&rt) > line + 60.0, "it opens for its question");
    assert!(!at(&rt, "pill-next").focusable, "only the person can go on");
    click(&mut rt, "pill-yes");
    assert!(has(&rt, "Answered: “Book it”"));
    rt.frame(2.0);
    assert_eq!(tall(&rt), line, "and is one line again");
    click(&mut rt, "pill-next");
    click(&mut rt, "pill-next");
    assert!(has(&rt, "Larch Hut is booked for two on 12 July."));
    // A press on its field takes what is typed.
    assert!(!at(&rt, "agent-send").focusable);
    click(&mut rt, "pill-field");
    "why".chars().for_each(|c| press(&mut rt, Key::Text(c.to_string())));
    assert_eq!(at(&rt, "pill-field").text.as_deref(), Some("why"), "the card takes the words");
    click(&mut rt, "agent-send");
    assert!(has(&rt, "“Comparing three huts”"), "a follow-up is a new run");
    assert!(at(&rt, "agent-stop").focusable);
    let option_return = |rt: &mut Runtime<Docs>| {
        rt.key(KeyEvent { key: Key::Enter, mods: Mods { alt: true, ..Mods::default() } });
        rt.frame(1.0);
        rt.frame(1.0);
    };
    assert!(!rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some("pill-row-0")));
    let card = |rt: &Runtime<Docs>| rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some("pill-field"));
    assert!(card(&rt));
    assert!(rt.state.play.pill.typing());
    // A press on the page beside the card takes the keys and leaves it, and one on the card neither.
    click(&mut rt, "pill-now");
    assert!(card(&rt));
    click(&mut rt, "pill-about");
    assert!(card(&rt) && !rt.state.play.pill.typing());
    option_return(&mut rt);
    press(&mut rt, Key::Escape);
    assert!(!card(&rt) && tall(&rt) == line, "Escape makes it small");
    click(&mut rt, "pill-line");
    assert!(card(&rt) && rt.state.play.pill.typing(), "a press opens it, to type at once");

    // Whatever it shows, at any width, the box stays in its page and under its edge.
    for w in [390.0, 700.0, 1000.0, 1600.0] {
        for (show, words) in crate::live_pill::SHOWS {
            let mut rt = app().headless_runtime((w, 6000.0), Env::new(false, 1.0));
            rt.state.live_pill(show);
            (0..3).for_each(|_| _ = rt.frame(1.0));
            let ([fx, fy, fw, _], [x, y, bw, bh]) = (at(&rt, "live-frame").rect, at(&rt, "pill-window").rect);
            assert!(x >= fx && x + bw <= fx + fw && y >= fy, "{words} at {w}: the window stays in its frame");
            let b = rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some("pill-box")).unwrap_or_else(|| panic!("{words}: nothing over the page"));
            assert!(b.rect[0] >= x + 8.0 && b.rect[0] + b.rect[2] <= x + bw - 8.0 && b.rect[1] >= y && b.rect[1] + b.rect[3] <= y + bh, "{words} at {w}: {:?} in {:?}", b.rect, [x, y, bw, bh]);
        }
    }
}

#[test]
fn wizard() {
    let mut rt = open("wizard");
    let title = |rt: &Runtime<Docs>| at(rt, "trip-title").text.unwrap_or_default();
    let has = |rt: &Runtime<Docs>, key: &str| rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some(key));
    let option = |rt: &mut Runtime<Docs>, key: Key| {
        rt.key(KeyEvent { key, mods: Mods { alt: true, ..Mods::default() } });
        rt.frame(1.0);
        rt.frame(1.0);
    };
    let (first, asks, last) = ("Where are you going?", "Add your calendar", "Ready to go");
    let next = at(&rt, "trip-next").rect;
    let primary = at(&rt, "trip-next").fill;
    assert_eq!(at(&rt, "trip-stepper").role, "tablist", "wizard stepper carries tablist role for step tabs");
    assert!(title(&rt) == first && !has(&rt, "trip-back"), "nowhere to go back to");
    click(&mut rt, "trip-next");
    assert_eq!((title(&rt).as_str(), at(&rt, "trip-next").rect), (asks, next), "Continue stays where it is");
    click(&mut rt, "trip-back");
    assert_eq!(title(&rt), first);
    click(&mut rt, "trip-step-2");
    assert_eq!((title(&rt).as_str(), at(&rt, "trip-next").rect), (last, next), "a press on a step's name goes there");

    // The keys go back and on, and stay at the ends.
    option(&mut rt, Key::Right);
    assert_eq!(title(&rt), last, "only Continue ends it");
    option(&mut rt, Key::Left);
    option(&mut rt, Key::Left);
    option(&mut rt, Key::Left);
    assert_eq!(title(&rt), first);

    // A button reached with Tab keeps its own Return: Back goes back, and nothing ends by surprise.
    click(&mut rt, "trip-step-2");
    let tab_to = |rt: &mut Runtime<Docs>, key: &str| {
        for _ in 0..12 {
            press(rt, Key::Tab);
            if at(rt, key).focused {
                return;
            }
        }
        panic!("Tab does not reach {key}");
    };
    tab_to(&mut rt, "trip-back");
    press(&mut rt, Key::Enter);
    assert!(title(&rt) == asks && at(&rt, "trip-back").focused, "and keeps the ring, to be pressed again");
    press(&mut rt, Key::Enter);
    assert!(title(&rt) == first && at(&rt, "trip-window").focused, "there is no Back here, so the wizard has the keys");

    // A control only clicked does not: Return goes on, and leaves what was picked.
    click(&mut rt, "trip-train");
    let off = at(&rt, "trip-train").fill;
    press(&mut rt, Key::Enter);
    assert_eq!(title(&rt), asks);
    click(&mut rt, "trip-back");
    assert_eq!(at(&rt, "trip-train").fill, off, "the switch is as it was left");
    click(&mut rt, "trip-place-city");
    press(&mut rt, Key::Enter);
    assert_eq!(title(&rt), asks);
    tab_to(&mut rt, "trip-step-0");
    press(&mut rt, Key::Enter);
    assert!(rt.state.play.wizard.connected(), "on a name Return is the primary button, as in the welcome: here the step's own");
    click(&mut rt, "show-asks");
    tab_to(&mut rt, "trip-step-0");
    press(&mut rt, space());
    assert!(at(&rt, "trip-step-0").focused, "the name gone to keeps the ring");
    assert_eq!((title(&rt).as_str(), rt.state.play.wizard.connected()), (first, false));

    // Nor does one reached with Tab and changed with the keys: only a button has a Return of its own.
    for (on, change) in [("trip-place-lakes", Key::Right), ("trip-train", space())] {
        click(&mut rt, "trip-step-0");
        tab_to(&mut rt, on);
        press(&mut rt, change);
        let (place, train) = (rt.state.play.wizard.place(), at(&rt, "trip-train").fill);
        press(&mut rt, Key::Enter);
        assert_eq!(title(&rt), asks, "from {on}");
        click(&mut rt, "trip-step-0");
        assert_eq!((rt.state.play.wizard.place(), at(&rt, "trip-train").fill), (place, train), "{on} is as it was left");
    }
    click(&mut rt, "trip-next");
    tab_to(&mut rt, "trip-connect");
    press(&mut rt, Key::Enter);
    assert!(rt.state.play.wizard.connected());
    click(&mut rt, "show-first");

    // Return is the primary button: the step's own first, then Continue.
    press(&mut rt, Key::Enter);
    assert_eq!(title(&rt), asks);
    assert!(at(&rt, "trip-connect").fill == primary && at(&rt, "trip-next").fill != primary, "only the step's own is the primary one");
    press(&mut rt, Key::Enter);
    assert_eq!(title(&rt), "Your calendar is ready");
    press(&mut rt, Key::Enter);
    assert_eq!(title(&rt), last);
    press(&mut rt, Key::Enter);
    assert!(!has(&rt, "trip-root") && has(&rt, "trip-again"), "and the last one ends it");
    click(&mut rt, "trip-again");
    click(&mut rt, "trip-skip");
    assert!(!has(&rt, "trip-root"), "Skip leaves at once");

    // A text field in a step keeps its keys: ⌥← goes back a word there, not a step.
    #[derive(Default)]
    struct Typed {
        words: rune::TextEdit,
        moves: usize,
    }
    let spec = AppSpec::new("field", (400.0, 300.0), Typed::default, |s: &Typed, _| {
        let t = Theme::default_theme();
        let l = Look::new(&t, t.space_color(theme::DEFAULT_SPACE_HUE));
        let field = lointain_ui::field::Field::new(&l, "name", "Name", &s.words).edit(|s: &mut Typed| &mut s.words);
        rune::col().key("home").w_full().h_full().focusable(true).child(field).on_key_preview(|s: &mut Typed, ev, tx| {
            let ours = !lointain_ui::wizard::is_taken(ev, "w", &[], tx) && lointain_ui::wizard::move_for_key(ev, 1, 3).is_some();
            s.moves += usize::from(ours);
            ours
        })
    });
    let mut field = App::new(spec).headless_runtime((400.0, 300.0), Env::new(false, 1.0));
    field.frame(1.0);
    for (on, moves) in [("name", 0), ("home", 1)] {
        field.click(on);
        field.frame(1.0);
        field.key(KeyEvent { key: Key::Left, mods: Mods { alt: true, ..Mods::default() } });
        field.frame(1.0);
        assert_eq!(field.state.moves, moves, "with the focus on {on}");
    }

    // The example with its keys, as its code says.
    let step = |rt: &Runtime<Docs>| (rt.state.keys_step, rt.state.keys_done);
    click(&mut rt, "keys-wizard-next");
    assert!(at(&rt, "keys-window").focused, "the keys stay in it");
    press(&mut rt, Key::Enter);
    assert_eq!(step(&rt), (1, true), "Return sets up first");
    click(&mut rt, "wizard-side-right");
    assert_eq!(rt.state.side, "right", "the picture's step follows what is picked");
    click(&mut rt, "picture-wizard-next");
    assert_eq!(rt.state.side_step, 1);
    rt.click("keys-window");
    rt.frame(1.0);
    option(&mut rt, Key::Left);
    option(&mut rt, Key::Left);
    assert_eq!(step(&rt), (0, true));
    option(&mut rt, Key::Right);
    press(&mut rt, Key::Enter);
    press(&mut rt, Key::Enter);
    assert_eq!(step(&rt), (0, false), "done, it starts again");

    // At any width, on every step, its foot is whole and the picture gives way first.
    for (w, picture) in [(320.0, false), (390.0, false), (640.0, false), (700.0, true), (900.0, true), (960.0, true), (1240.0, true), (1600.0, true)] {
        for (show, words) in crate::live_wizard::SHOWS {
            let mut rt = app().headless_runtime((w, 6000.0), Env::new(false, 1.0));
            rt.state.live_wizard(show);
            (0..3).for_each(|_| _ = rt.frame(1.0));
            let ([fx, _, fw, _], [x, y, bw, bh]) = (at(&rt, "live-frame").rect, at(&rt, "trip-window").rect);
            assert!(x >= fx && x + bw <= fx + fw, "{words} at {w}: it stays in its frame");
            for key in ["trip-next", "trip-skip"] {
                let r = at(&rt, key).rect;
                assert!(r[0] >= x && r[0] + r[2] <= x + bw && r[1] >= y && r[1] + r[3] <= y + bh, "{words} at {w}: {key} {r:?}");
            }
            let (name, control) = (rt.elements().into_iter().find(|e| !e.exiting && e.path.contains("plain-wizard") && e.text.as_deref() == Some("Search") && !e.path.contains("stepper")).expect("the row's name").rect, at(&rt, "wizard-search").rect);
            assert!(name[0] + name[2] <= control[0] && name[3] < 25.0, "at {w}: {name:?} beside {control:?}");
            assert!(w < 960.0 || has(&rt, "picture-wizard-picture"), "the example with a picture has one at {w}");
            // The examples too: names, Skip and both buttons whole, and none over another.
            for (of, line) in [("plain-wizard", ["back", "next"]), ("keys-wizard", ["step-2", "skip"]), ("plain-wizard", ["step-0", "step-2"])] {
                let [sheet, a, b] = ["root", line[0], line[1]].map(|k| at(&rt, &format!("{of}-{k}")).rect);
                assert!(a[0] >= sheet[0] && a[0] + a[2] <= b[0] && b[0] + b[2] <= sheet[0] + sheet[2], "{of} at {w}: {line:?} {a:?} {b:?} in {sheet:?}");
            }
            assert_eq!(has(&rt, "trip-picture"), picture && show != crate::live_wizard::Show::Narrow, "{words} at {w}");
        }
    }
}
