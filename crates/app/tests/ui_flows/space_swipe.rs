//! Swiping sideways on the sidebar to change Space (`crates/app/src/space_swipe.rs`), driven by
//! phased trackpad events through Rune's real wheel routing: a swipe past the threshold switches
//! and slides the new Space home, a short one springs back, a flick switches early, nothing wraps
//! past the ends, up-and-down still scrolls the tab list, momentum after a swipe goes nowhere, a
//! sideways mouse wheel steps one Space, and the setting turns it all off.

use lointain::space_swipe;
use lointain::state::State;
use rune::{GesturePhase, Key, Mods, PhysicalInput, Runtime, WheelEvent};

use crate::common::{assert_state_invariants, click_point, main_runtime, rect_of, runtime_for, send_key};

const SIZE: (f32, f32) = (1100.0, 760.0);

fn rt_with(tweak: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut s = State::demo();
    s.bar_inline = true;
    tweak(&mut s);
    runtime_for(s, SIZE)
}

/// A point over the tab list, where a person's fingers would be.
fn over_list(rt: &Runtime<State>) -> (f32, f32) {
    let r = rect_of(rt, "tab-list").expect("tab list drawn");
    (r[0] + r[2] * 0.5, r[1] + 20.0)
}

fn pad(rt: &mut Runtime<State>, at: (f32, f32), dx: f32, dy: f32, phase: GesturePhase) {
    rt.wheel_event(WheelEvent::new(dx, dy).at(at.0, at.1).precise(true).phase(phase));
    rt.frame(1.0 / 120.0);
}

/// Fingers down, `steps` moves of `(dx, dy)`, fingers up.
fn swipe(rt: &mut Runtime<State>, at: (f32, f32), steps: usize, dx: f32, dy: f32) {
    pad(rt, at, 0.0, 0.0, GesturePhase::Began);
    for _ in 0..steps {
        pad(rt, at, dx, dy, GesturePhase::Moved);
    }
    pad(rt, at, 0.0, 0.0, GesturePhase::Ended);
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

fn names(rt: &Runtime<State>) -> Vec<String> {
    rt.state.b.spaces.iter().map(|s| s.name.clone()).collect()
}

fn active_name(rt: &Runtime<State>) -> String {
    rt.state.b.current().name.clone()
}

#[test]
fn a_long_swipe_left_switches_to_the_next_space_and_slides_it_home() {
    let mut rt = rt_with(|_| {});
    assert_eq!(names(&rt), ["Personal", "Work", "Reading"]);
    let at = over_list(&rt);
    let w = rt.state.theme.layout.sidebar_width;

    // Mid-swipe: the content follows the fingers and Work is drawn beside it.
    pad(&mut rt, at, 0.0, 0.0, GesturePhase::Began);
    for _ in 0..12 {
        pad(&mut rt, at, -8.0, 0.0, GesturePhase::Moved);
    }
    assert_eq!(active_name(&rt), "Personal", "nothing switches under the fingers");
    assert!((rt.state.space_swipe.dx + 96.0).abs() < 0.5, "content follows the fingers: {}", rt.state.space_swipe.dx);
    assert!(rect_of(&rt, "space-swipe-ghost").is_some(), "the next Space is drawn beside");
    let pane = rect_of(&rt, "space-pane").unwrap();
    let ghost = rect_of(&rt, "space-swipe-ghost").unwrap();
    assert!(ghost[0] > pane[0] && (ghost[0] - pane[0] - w).abs() < 12.0, "Work comes in from the right, a sidebar away: {pane:?} {ghost:?}");
    assert!(lointain::view::look(&rt.state).fingerprint() != lointain::look::Look::new(&rt.state.theme, rt.state.b.current().color(&rt.state.theme)).fingerprint(), "the colour blends toward Work");

    // Let go past a third: Work is the active Space, sliding the rest of the way in.
    pad(&mut rt, at, -6.0, 0.0, GesturePhase::Moved);
    pad(&mut rt, at, 0.0, 0.0, GesturePhase::Ended);
    assert_eq!(active_name(&rt), "Work");
    assert!(rt.state.space_swipe.dx > 0.0, "the new Space starts where it was drawn and slides home");
    settle(&mut rt);
    assert_eq!(rt.state.space_swipe.dx, 0.0);
    assert!(rect_of(&rt, "space-swipe-ghost").is_none(), "at rest nothing extra is drawn");
    assert!(!rt.state.space_swipe.is_active());

    // And back: a swipe right returns to Personal.
    swipe(&mut rt, at, 14, 8.0, 0.0);
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Personal");
}

#[test]
fn a_short_swipe_springs_back_and_a_flick_switches() {
    let mut rt = rt_with(|_| {});
    let at = over_list(&rt);
    // 24 pt, slowly (240 pt a second): not far enough, not fast enough.
    swipe(&mut rt, at, 12, -2.0, 0.0);
    assert_eq!(active_name(&rt), "Personal", "24 pt is not enough");
    assert!(rt.state.space_swipe.dx < 0.0, "it springs back from where it was");
    settle(&mut rt);
    assert_eq!(rt.state.space_swipe.dx, 0.0);

    // The same travel, ending fast: a flick.
    pad(&mut rt, at, 0.0, 0.0, GesturePhase::Began);
    pad(&mut rt, at, -6.0, 0.0, GesturePhase::Moved);
    pad(&mut rt, at, -14.0, 0.0, GesturePhase::Moved);
    pad(&mut rt, at, -16.0, 0.0, GesturePhase::Moved);
    pad(&mut rt, at, 0.0, 0.0, GesturePhase::Ended);
    assert_eq!(active_name(&rt), "Work");
}

#[test]
fn nothing_past_the_ends_the_content_gives_and_comes_back() {
    let mut rt = rt_with(|_| {});
    let at = over_list(&rt);
    let w = rt.state.theme.layout.sidebar_width;
    pad(&mut rt, at, 0.0, 0.0, GesturePhase::Began);
    for _ in 0..40 {
        pad(&mut rt, at, 10.0, 0.0, GesturePhase::Moved);
    }
    let dx = rt.state.space_swipe.dx;
    assert!(dx > 0.0 && dx < w / 3.0, "a rubber band before the first Space: {dx}");
    assert!(rect_of(&rt, "space-swipe-ghost").is_none(), "no Space to draw there");
    pad(&mut rt, at, 0.0, 0.0, GesturePhase::Ended);
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Personal", "no wrapping to the last Space");
    assert_eq!(rt.state.space_swipe.dx, 0.0);
}

#[test]
fn up_and_down_still_scrolls_the_tab_list_and_momentum_after_a_swipe_goes_nowhere() {
    let mut rt = rt_with(|s| {
        let sp = s.b.active_space;
        for i in 0..60 {
            let id = s.b.new_tab(sp, &format!("https://example.com/{i}")).unwrap();
            let t = s.b.tab_mut(id).unwrap();
            t.title = format!("Page {i}");
            t.loading = false;
        }
        let first = s.b.current().tabs[0];
        s.b.select_tab(first).unwrap();
    });
    settle(&mut rt);
    let at = over_list(&rt);
    let first = rt.state.b.current().tabs[0];
    let key = format!("tab-{}", first.0);
    let before = rect_of(&rt, &key).unwrap()[1];
    // Mostly down, a little sideways: the list scrolls, the Space stays.
    swipe(&mut rt, at, 10, -2.0, -14.0);
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Personal");
    assert_eq!(rt.state.space_swipe.dx, 0.0, "the sidebar never moved sideways");
    let after = rect_of(&rt, &key).unwrap()[1];
    assert!(after < before - 40.0, "the tab list scrolled: {before} -> {after}");

    // A swipe, then the trackpad's coasting: one Space, not two.
    swipe(&mut rt, at, 14, -8.0, 0.0);
    assert_eq!(active_name(&rt), "Work");
    for _ in 0..20 {
        rt.wheel_event(WheelEvent::new(-30.0, 0.0).at(at.0, at.1).precise(true).momentum(true).phase(GesturePhase::Moved));
        rt.frame(1.0 / 120.0);
    }
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Work", "momentum is swallowed");
}

#[test]
fn a_sideways_mouse_wheel_steps_one_space_per_slide() {
    let mut rt = rt_with(|_| {});
    let at = over_list(&rt);
    rt.wheel_xy(at.0, at.1, -40.0, 0.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(active_name(&rt), "Work");
    // A held tilt wheel repeats faster than the slide: one Space per slide.
    rt.wheel_xy(at.0, at.1, -40.0, 0.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(active_name(&rt), "Work");
    settle(&mut rt);
    rt.wheel_xy(at.0, at.1, -40.0, 0.0);
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Reading");
    rt.wheel_xy(at.0, at.1, -40.0, 0.0);
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Reading", "no wrapping");
}

#[test]
fn off_in_the_settings_the_sidebar_ignores_sideways_swipes() {
    let mut rt = rt_with(|s| s.config.sidebar.swipe_spaces = false);
    let at = over_list(&rt);
    swipe(&mut rt, at, 20, -10.0, 0.0);
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Personal");
    assert_eq!(rt.state.space_swipe.dx, 0.0);
}

#[test]
fn under_reduce_motion_a_swipe_switches_without_sliding() {
    let mut s = State::demo();
    s.bar_inline = true;
    space_swipe::pose(&mut s, -150.0);
    assert!(s.space_swipe.dx < 0.0);
    // The model side: `neighbour` finds no Space past either end.
    assert_eq!(space_swipe::neighbour(&s, -1), None);
    assert_eq!(space_swipe::neighbour(&s, 1), Some(s.b.spaces[1].id));
}

/// A swipe as macOS sends it: the fingers' phases, then the system's own coasting as a second
/// Began..Ended run right after (Rune tells it is momentum by its timing, no flag on the events),
/// and a second swipe after it, without the pointer moving in between.
#[test]
fn a_second_swipe_right_after_the_first_switches_again() {
    let mut rt = rt_with(|_| {});
    let at = over_list(&rt);
    let mac_swipe = |rt: &mut Runtime<State>, dx: f32| {
        pad(rt, at, 0.0, 0.0, GesturePhase::Began);
        for _ in 0..14 {
            pad(rt, at, dx, 0.0, GesturePhase::Moved);
        }
        pad(rt, at, 0.0, 0.0, GesturePhase::Ended);
        // The system's coasting, within a frame of the lift.
        pad(rt, at, dx * 0.8, 0.0, GesturePhase::Began);
        let mut v = dx * 0.8;
        for _ in 0..30 {
            v *= 0.9;
            pad(rt, at, v, 0.0, GesturePhase::Moved);
        }
        pad(rt, at, 0.0, 0.0, GesturePhase::Ended);
    };
    mac_swipe(&mut rt, -8.0);
    assert_eq!(active_name(&rt), "Work");
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    mac_swipe(&mut rt, -8.0);
    assert_eq!(active_name(&rt), "Reading", "the second swipe switches too");
    settle(&mut rt);
    mac_swipe(&mut rt, 8.0);
    assert_eq!(active_name(&rt), "Work", "and back");
}

/// After a switch the new Space's page takes the keys, so the browser window is no longer the
/// key window (Rune hears it lose focus) while the pointer rests on the sidebar: the next swipe
/// must still switch, without the pointer moving first.
#[test]
fn a_swipe_still_switches_after_the_page_took_the_keys() {
    let mut rt = rt_with(|_| {});
    let at = over_list(&rt);
    rt.pointer_move(at.0, at.1);
    rt.frame(1.0 / 60.0);
    rt.window_focus(false);
    rt.frame(1.0 / 60.0);
    swipe(&mut rt, at, 14, -8.0, 0.0);
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Work", "the first swipe, the window not key");
    rt.window_focus(true);
    rt.frame(1.0 / 60.0);
    rt.window_focus(false);
    rt.frame(1.0 / 60.0);
    swipe(&mut rt, at, 14, -8.0, 0.0);
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Reading", "the second swipe, after the page took the keys again");
}

/// One swipe switches one Space. Switching keeps the main thread a while, so macOS's coasting
/// can reach Rune more than 50 ms after the lift, too late for it to be told apart from a new
/// gesture: it then looked like a fast second swipe and switched a second Space.
#[test]
fn coasting_that_arrives_late_does_not_switch_a_second_space() {
    let mut rt = rt_with(|_| {});
    let at = over_list(&rt);
    swipe(&mut rt, at, 14, -8.0, 0.0);
    assert_eq!(active_name(&rt), "Work");
    // 100 ms later, the coasting as a phased run of its own, fast and fading.
    for _ in 0..12 {
        rt.frame(1.0 / 120.0);
    }
    pad(&mut rt, at, -9.0, 0.0, GesturePhase::Began);
    let mut v = -9.0;
    for _ in 0..50 {
        v *= 0.95;
        pad(&mut rt, at, v, 0.0, GesturePhase::Moved);
    }
    pad(&mut rt, at, 0.0, 0.0, GesturePhase::Ended);
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Work", "the coasting is the first swipe's, not a second swipe");
    assert_eq!(rt.state.space_swipe.dx, 0.0);
    // A real second swipe, later, still switches.
    swipe(&mut rt, at, 14, -8.0, 0.0);
    assert_eq!(active_name(&rt), "Reading");
}

/// Letting go, the content glides home in one direction and stops: it never swings past home
/// and back (a springy settle read as the Spaces bouncing), whether the swipe switched, sprang
/// back, or the fingers were still pulling outward as they lifted.
#[test]
fn letting_go_glides_home_without_swinging_back_and_forth() {
    let watch = |rt: &mut Runtime<State>| {
        let start = rt.state.space_swipe.dx;
        assert!(start != 0.0, "it settles from where it was let go");
        let mut last = start.abs();
        for _ in 0..90 {
            rt.frame(1.0 / 120.0);
            let dx = rt.state.space_swipe.dx;
            assert!(dx == 0.0 || dx.signum() == start.signum(), "never past home: {start} then {dx}");
            assert!(dx.abs() <= last + 0.01, "only ever closer to home: {last} then {}", dx.abs());
            last = dx.abs();
        }
        assert_eq!(rt.state.space_swipe.dx, 0.0);
    };
    let mut rt = rt_with(|_| {});
    let at = over_list(&rt);
    // A fast swipe that switches.
    swipe(&mut rt, at, 10, -14.0, 0.0);
    assert_eq!(active_name(&rt), "Work");
    watch(&mut rt);
    // A slow, short one that springs back, the fingers still moving outward as they lift.
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    pad(&mut rt, at, 0.0, 0.0, GesturePhase::Began);
    for _ in 0..10 {
        pad(&mut rt, at, -2.0, 0.0, GesturePhase::Moved);
    }
    pad(&mut rt, at, -3.0, 0.0, GesturePhase::Moved);
    pad(&mut rt, at, 0.0, 0.0, GesturePhase::Ended);
    assert_eq!(active_name(&rt), "Work");
    watch(&mut rt);
}

/// However late the coasting reaches the sidebar (the main thread held up by the switch), until
/// fingers touch the trackpad again it is the last swipe's: one swipe never switches two Spaces.
#[test]
fn coasting_macos_reports_never_switches_a_second_space_however_late() {
    use lointain_engine::Event;
    use lointain_engine::seam::{Replay, Step};
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    replay.borrow_mut().world.finger_touchdowns = Some(1);
    let mut rt = rt_with(|s| s.engine = engine);
    let at = over_list(&rt);
    swipe(&mut rt, at, 14, -8.0, 0.0);
    assert_eq!(active_name(&rt), "Work");
    // 0.6 s on, well past the time it allows by itself, the coasting arrives as its own run
    // (no touchdown: the count stays).
    for _ in 0..36 {
        rt.frame(1.0 / 60.0);
    }
    for _ in 0..2 {
        pad(&mut rt, at, -10.0, 0.0, GesturePhase::Began);
        let mut v = -10.0;
        for _ in 0..30 {
            v *= 0.93;
            pad(&mut rt, at, v, 0.0, GesturePhase::Moved);
        }
        pad(&mut rt, at, 0.0, 0.0, GesturePhase::Ended);
    }
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Work", "the coasting is the first swipe's");
    // Fingers down again: a swipe.
    replay.borrow_mut().world.finger_touchdowns = Some(2);
    swipe(&mut rt, at, 14, -8.0, 0.0);
    assert_eq!(active_name(&rt), "Reading");
}

/// Swipes chain as fast as the hand goes: each touchdown starts a swipe at once, even while the
/// last one is still landing and its coasting still arrives, and a flick goes the way its own
/// fingers travel, even when it catches the content on the far side of home. Three quick flicks,
/// three Spaces, one each.
#[test]
fn quick_swipes_chain_one_space_each() {
    use lointain_engine::Event;
    use lointain_engine::seam::{Replay, Step};
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    let mut rt = rt_with(|s| {
        s.engine = engine;
        s.b.new_space_background("Travel");
    });
    assert_eq!(names(&rt), ["Personal", "Work", "Reading", "Travel"]);
    let at = over_list(&rt);
    let mut touches = 0u64;
    let flick = |rt: &mut Runtime<State>, touches: &mut u64, dx: f32| {
        *touches += 1;
        replay.borrow_mut().world.finger_touchdowns = Some(*touches);
        pad(rt, at, 0.0, 0.0, GesturePhase::Began);
        for _ in 0..5 {
            pad(rt, at, dx, 0.0, GesturePhase::Moved);
        }
        pad(rt, at, 0.0, 0.0, GesturePhase::Ended);
        // A few frames of its coasting before the next flick lands.
        pad(rt, at, dx * 0.8, 0.0, GesturePhase::Began);
        pad(rt, at, dx * 0.6, 0.0, GesturePhase::Moved);
    };
    flick(&mut rt, &mut touches, -14.0);
    assert_eq!(active_name(&rt), "Work");
    flick(&mut rt, &mut touches, -14.0);
    assert_eq!(active_name(&rt), "Reading", "the second flick, 50 ms after the first");
    flick(&mut rt, &mut touches, -14.0);
    assert_eq!(active_name(&rt), "Travel", "the third");
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Travel");
    assert_eq!(rt.state.space_swipe.dx, 0.0);
    // And back the same way.
    flick(&mut rt, &mut touches, 14.0);
    flick(&mut rt, &mut touches, 14.0);
    settle(&mut rt);
    assert_eq!(active_name(&rt), "Work");
}

/// A chain so quick the next swipe touches down within 50 ms of the last lift: Rune takes the
/// whole new swipe for the last one's coasting (it marks its events as momentum), yet the
/// fingers counted down again make it a swipe, every event of it.
#[test]
fn a_touchdown_right_after_the_lift_is_a_swipe_though_rune_calls_it_coasting() {
    use lointain_engine::Event;
    use lointain_engine::seam::{Replay, Step};
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    replay.borrow_mut().world.finger_touchdowns = Some(1);
    let mut rt = rt_with(|s| s.engine = engine);
    let at = over_list(&rt);
    let quick = |rt: &mut Runtime<State>| {
        pad(rt, at, 0.0, 0.0, GesturePhase::Began);
        for _ in 0..5 {
            pad(rt, at, -14.0, 0.0, GesturePhase::Moved);
        }
        pad(rt, at, 0.0, 0.0, GesturePhase::Ended);
    };
    quick(&mut rt);
    assert_eq!(active_name(&rt), "Work");
    // The next touchdown at once, one frame after the lift.
    replay.borrow_mut().world.finger_touchdowns = Some(2);
    quick(&mut rt);
    assert_eq!(active_name(&rt), "Reading", "the chained swipe switched too");
}

/// Scenario 12: Two-finger Space swipe colliding with multi-tab selection and coasting momentum.
#[test]
fn scenario_12_space_swipe_and_multiselection_collision() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    // Ensure at least 3 spaces exist
    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, ..Mods::default() });
    send_key(&mut rt, Key::Command('n'), Mods { cmd: true, ..Mods::default() });
    let first_sp = rt.state.b.spaces[0].id;
    while rt.state.b.active_space != first_sp {
        send_key(&mut rt, Key::Left, Mods { cmd: true, alt: true, ..Mods::default() });
    }
    rt.frame(1.0 / 60.0);

    // Multi-select a regular tab row in Space 0 via real Cmd-click (must find & select it!)
    let t = rt.state.b.current().tabs[0];
    let r = rect_of(&rt, &format!("tab-{}", t.0)).expect("regular tab row must be visible in sidebar");
    rt.physical_input(PhysicalInput::Modifiers(Mods { cmd: true, ..Mods::default() }));
    rt.frame(0.0);
    click_point(&mut rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.physical_input(PhysicalInput::Modifiers(Mods::default()));
    rt.frame(0.0);
    assert!(rt.state.is_tab_selected(t), "Cmd-click must select the tab row");

    // Fire a sideways trackpad swipe over the sidebar followed immediately by momentum coasting
    let swipe_events = [
        WheelEvent::new(-40.0, 0.0).at(120.0, 300.0).precise(true).phase(GesturePhase::Began),
        WheelEvent::new(-120.0, 0.0).at(120.0, 300.0).precise(true).phase(GesturePhase::Moved),
        WheelEvent::new(-10.0, 0.0).at(120.0, 300.0).precise(true).phase(GesturePhase::Ended),
        // Late momentum coasting must NOT trigger a second Space switch
        WheelEvent::new(-100.0, 0.0).at(120.0, 300.0).precise(true).momentum(true).phase(GesturePhase::Moved),
        WheelEvent::new(-100.0, 0.0).at(120.0, 300.0).precise(true).momentum(true).phase(GesturePhase::Ended),
    ];
    for ev in swipe_events {
        rt.wheel_event(ev);
        rt.frame(1.0 / 60.0);
    }
    // Must advance to spaces[1] (proving swipe worked) and NEVER skip to spaces[2]
    assert_eq!(
        rt.state.b.active_space,
        rt.state.b.spaces[1].id,
        "one trackpad swipe with coasting must advance exactly one Space (to spaces[1])"
    );
    assert_state_invariants(&rt.state, "scenario_12");
}
