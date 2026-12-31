//! Settings > Look > Text size: all of Lointain's own text follows it, nothing is cut or lies over
//! something else at its largest, and ⌘+, ⌘- and ⌘0 change it on Lointain's own pages.

use std::collections::HashSet;

use lointain::state::State;
use lointain::{INITIAL, SCENES, spec};
use lointain_core::config_edit::TomlValue;
use rune::{App, ElementInfo, Env, Key, KeyEvent, Mods, Runtime};

use crate::common::rect_of;

/// What is over something else, or stands out of it, on purpose, whatever the size: the scenes, by the
/// start of their name, and the place.
const MEANT: &[(&str, &str)] = &[
    // The Space that slides in is drawn whole, and the sidebar cuts it: it scrolls once it lands.
    ("space-swipe", "space-swipe-ghost"),
    // What the bar would complete stands behind what is typed, letter on letter.
    ("", "/bar-input"),
    // The scene of an answer longer than any button.
    ("agent-asks-long", "WWWW"),
    // The count sits on the corner of what is dragged.
    ("selection-drag", "/lifted"),
];

fn at(name: &str, size: &str, window: (f32, f32)) -> Runtime<State> {
    let mut s = State::demo();
    SCENES.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no scene {name}")).1(&mut s);
    let _ = s.set_setting("text_size", TomlValue::Str(size.into()));
    INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(spec()).headless_runtime(window, Env::new(true, 1.0));
    rt.set_system_reduced_motion(true);
    for i in 0..4 {
        rt.frame(f64::from(i) * 0.25);
    }
    rt
}

/// Where the words of `e` are drawn, down to the last line of them.
fn words(e: &ElementInfo) -> Option<[f32; 4]> {
    let [w, h] = e.text_size?;
    let shown = e.text.as_deref().is_some_and(|t| !t.trim().is_empty()) && !e.exiting && e.opacity > 0.05 && e.visible[2] > 0.0 && e.visible[3] > e.rect[3] - 1.0;
    shown.then(|| [e.rect[0] + e.inset[0], e.rect[1] + (e.rect[3] - h).min(0.0) * 0.5, w.min(e.rect[2]), h.max(e.rect[3])])
}

/// What is wrong with the words of a scene, by the path of each: they are taller than a box around
/// them that has a height of its own, are cut on a button, or lie over other words beside them.
fn faults(rt: &Runtime<State>) -> HashSet<String> {
    let all = &rt.elements();
    let mut out = HashSet::new();
    let parents = |mut n: usize| {
        std::iter::from_fn(move || {
            n = all[n].parent?;
            Some(n)
        })
    };
    let texts: Vec<(usize, [f32; 4])> = all.iter().enumerate().filter_map(|(n, e)| Some((n, words(e)?))).collect();
    for &(n, r) in &texts {
        // A button that says its own name says all of it. A tab, a page or a file is named by others.
        let e = &all[n];
        if e.text_cut && parents(n).next().is_some_and(|p| all[p].role == "button" && all[p].label == e.text) {
            out.insert(format!("{:?} is cut in {}", e.text.as_deref().unwrap_or(""), all[n].path));
        }
        for p in parents(n) {
            let b = &all[p];
            // What scrolls holds more than it shows, and a box with no height is only a place.
            if b.clips || b.scroll_axes != [false; 2] || b.rect[3] < 1.0 {
                break;
            }
            if r[1] < b.rect[1] - 1.0 || r[1] + r[3] > b.rect[1] + b.rect[3] + 1.0 {
                out.insert(format!("{:?} is taller than {}", all[n].text.as_deref().unwrap_or(""), b.path));
                break;
            }
        }
    }
    for (i, &(a, ra)) in texts.iter().enumerate() {
        let of_a: Vec<usize> = parents(a).take(4).collect();
        for &(b, rb) in &texts[i + 1..] {
            // Only what shares a row or a small card: a menu is over the page on purpose.
            if !parents(b).take(4).any(|p| of_a.contains(&p) && all[p].rect[3] < 400.0) {
                continue;
            }
            let over = |k: usize| (ra[k] + ra[k + 2]).min(rb[k] + rb[k + 2]) - ra[k].max(rb[k]);
            if over(0) > 2.0 && over(1) > 3.0 {
                out.insert(format!("{:?} lies over {:?} in {}", all[a].text.as_deref().unwrap_or(""), all[b].text.as_deref().unwrap_or(""), all[b].path));
            }
        }
    }
    out
}

#[test]
fn text_fits_at_the_largest_size() {
    let names: Vec<&str> = SCENES.iter().map(|(n, _)| *n).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let mut wrong: Vec<String> = std::thread::scope(|scope| {
        let work = || {
            let mut wrong = vec![];
            while let Some(name) = names.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                for window in [(1320.0, 860.0), (720.0, 480.0)] {
                    for size in ["default", "largest"] {
                        let found = faults(&at(name, size, window));
                        let found = found.iter().filter(|w| !MEANT.iter().any(|(n, what)| name.starts_with(n) && w.contains(what)));
                        wrong.extend(found.map(|w| format!("{name} {}x{} {size}: {w}", window.0, window.1)));
                    }
                }
            }
            wrong
        };
        let hands: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        hands.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    wrong.sort();
    assert!(wrong.is_empty(), "{} places where text does not fit:\n{}", wrong.len(), wrong.join("\n"));
}

/// ⌘+, ⌘- and ⌘0 on a page of Lointain's own: its text, a step at a time, and nothing past the ends.
#[test]
fn the_zoom_keys_size_lointain_s_own_text_on_its_own_pages() {
    for name in ["settings", "history"] {
        let mut rt = at(name, "default", (1320.0, 860.0));
        let mut press = |c: char| {
            rt.key(KeyEvent { key: Key::Command(c), mods: Mods { cmd: true, ..Default::default() } });
            rt.frame(1.25);
            (rt.state.config().text_size.clone(), rt.state.theme.font.scale, rect_of(&rt, "address").expect("the address")[3])
        };
        let steps = [('=', "large", 1.15, 41.0), ('=', "largest", 1.3, 47.0), ('=', "largest", 1.3, 47.0), ('-', "large", 1.15, 41.0), ('0', "default", 1.0, 36.0), ('-', "default", 1.0, 36.0)];
        for (key, size, scale, address) in steps {
            assert_eq!(press(key), (size.to_string(), scale, address), "{name}: after {key}");
        }
        assert!(rt.state.zoom_popover.is_none(), "{name}: the zoom of a website stays away");
    }
    // On a website they zoom the website, and Lointain's text stays.
    let mut rt = at("demo", "default", (1320.0, 860.0));
    rt.key(KeyEvent { key: Key::Command('='), mods: Mods { cmd: true, ..Default::default() } });
    rt.frame(1.25);
    assert!(rt.state.zoom_popover.is_some() && rt.state.config().text_size == "default");
}

/// It is chosen in Settings, holds in private browsing and in the dark, and a wrong word is refused.
#[test]
fn text_size_is_chosen_in_settings_and_holds_in_every_look() {
    let mut rt = at("settings", "default", (1320.0, 1400.0));
    rt.click("settings-text-size-largest");
    rt.frame(1.25);
    assert_eq!(rt.state.config().text_size, "largest");
    rt.update(|s, _| {
        let _ = s.set_setting("pages.scheme", TomlValue::Str("dark".into()));
    });
    rt.frame(1.5);
    assert!(rt.state.theme.dark() && rt.state.theme.font.scale == 1.3, "the dark look keeps it");
    rt.update(|s, _| {
        s.b.open_private("Private");
    });
    rt.frame(1.75);
    assert_eq!(rect_of(&rt, "address").expect("the address")[3], 47.0, "so does private browsing");
    assert!(rt.state.set_setting("text_size", TomlValue::Str("huge".into())).is_err());
}
