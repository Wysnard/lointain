//! macOS full screen: the window's three buttons are Lointain's own there, in the place macOS has
//! them in a window, and nowhere else. That macOS's own strip stays away is checked live
//! (`scripts/check-live-focus.sh` run 9).

use lointain::state::State;
use rune::{App, Env, Runtime};

const BUTTONS: [&str; 3] = ["window-close", "window-minimize", "window-leave-full-screen"];
/// Where macOS's own end, as Rune says while they are in the window.
const INSET: f32 = 76.0;

fn runtime(tweak: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut s = State::demo();
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    windowed(&mut rt);
    rt
}

fn windowed(rt: &mut Runtime<State>) {
    rt.set_full_screen(false);
    rt.set_titlebar_inset(INSET);
    rt.frame(1.0);
}

fn full_screen(rt: &mut Runtime<State>) {
    rt.set_full_screen(true);
    rt.set_titlebar_inset(0.0);
    rt.frame(1.0);
}

fn shown(rt: &Runtime<State>) -> Vec<[f32; 4]> {
    let els = rt.elements();
    BUTTONS.iter().filter_map(|k| els.iter().find(|e| !e.exiting && e.key.as_deref() == Some(k)).map(|e| e.rect)).collect()
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let [x, y, w, h] = rt.presented(key).unwrap().0;
    rt.pointer_move(x + w / 2.0, y + h / 2.0);
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    rt.frame(0.1);
}

#[test]
fn the_buttons_show_in_full_screen_only_and_never_move() {
    let looks: [(&str, fn(&mut State)); 4] = [
        ("sidebar", |_| {}),
        ("no sidebar", |s| (s.sidebar, s.sidebar_shown) = (false, 0.0)),
        ("sidebar on the right", |s| { let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into())); }),
        ("welcome", |s| s.open_welcome()),
    ];
    let mut places = vec![];
    for (name, tweak) in looks {
        let mut rt = runtime(tweak);
        assert!(shown(&rt).is_empty(), "{name}: in a window macOS draws them");
        full_screen(&mut rt);
        let now = shown(&rt);
        assert_eq!(now.len(), 3, "{name}: all three in full screen");
        places.push(now);
        windowed(&mut rt);
        assert!(shown(&rt).is_empty(), "{name}: macOS's own are back");
    }
    assert!(places.windows(2).all(|p| p[0] == p[1]), "one place, whatever is around them: {places:?}");
    let [x, y, ..] = places[0][0];
    assert_eq!((x, y), lointain_ui::window_buttons::AT, "where `main` puts macOS's own");
}

/// Leaving takes macOS about half a second, and its buttons come back at the end of it.
#[test]
fn on_the_way_out_they_stay_until_macos_has_its_own_back() {
    let mut rt = runtime(|_| {});
    full_screen(&mut rt);
    rt.set_full_screen(false);
    rt.frame(0.1);
    assert_eq!(shown(&rt).len(), 3, "no moment without buttons");
    rt.set_titlebar_inset(INSET);
    rt.frame(0.1);
    assert!(shown(&rt).is_empty(), "and none twice");
}

#[test]
fn red_closes_green_leaves_and_grey_does_nothing() {
    let mut rt = runtime(|_| {});
    full_screen(&mut rt);
    click(&mut rt, "window-minimize");
    assert!(rt.take_shell_request().is_none() && rt.take_full_screen_request().is_none(), "no minimizing in full screen");
    click(&mut rt, "window-leave-full-screen");
    assert_eq!(format!("{:?}", rt.take_full_screen_request()), "Some(Set(false))");
    assert!(rt.take_shell_request().is_none(), "green closes nothing");
    click(&mut rt, "window-close");
    assert_eq!(format!("{:?}", rt.take_shell_request()), "Some(Close)");
}
