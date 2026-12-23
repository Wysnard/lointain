//! Proposal 06 (Split view) regression tests:
//! - Explicit Side by side & Stack vertically controls highlighting the active layout
//! - Idempotent layout switching preserving focus, custom split share, and pane identity
//! - Swap panes & dedicated Separate tabs control keeping both tabs open
//! - Accessible tooltips on hover (and suppressed during drag)
//! - Active pane outer outline geometry preserving 1pt-inset real page placement
//! - Compact (720×480) Air & Private Night layout and Sidebar Peek parity.
//! - Rapid flips, closing one half, and both panes usable in the smallest window.

use lointain::split::{BTN_SEPARATE, BTN_SIDE_BY_SIDE, BTN_STACK, BTN_SWAP, CONTROLS, PANE_A, PANE_B};
use lointain::state::State;
use lointain_core::{Axis, Side};
use rune::{Env, Key, Mods, Runtime};

use crate::common::{assert_state_invariants, main_runtime, replay_state, runtime_for, send_key};

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let (r, _) = rt.presented(key).unwrap_or_else(|| panic!("missing element {key}"));
    let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn split_runtime(size: (f32, f32), private: bool) -> Runtime<State> {
    let mut s = State::demo();
    if private {
        let (p, _) = s.b.open_private("Private");
        let a = s.b.new_tab(p, "https://mail.example/inbox").unwrap();
        let b = s.b.new_tab(p, "https://bankofexample.com/signin").unwrap();
        s.b.split(a, b, Side::Right).unwrap();
    } else {
        let tabs = s.b.current().tabs.clone();
        s.b.split(tabs[0], tabs[1], Side::Right).unwrap();
    }
    let mut rt = Runtime::new(s, lointain::view::view, size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0);
    reveal(&mut rt);
    rt
}

fn reveal(rt: &mut Runtime<State>) {
    let (g, _) = rt.presented(lointain::split::DIVIDER_GRIP).unwrap();
    rt.pointer_move(g[0] + g[2] / 2.0, g[1] + g[3] / 2.0);
    rt.frame(0.0);
    rt.frame(0.26);
    rt.frame(0.4);
}

fn is_highlighted(rt: &Runtime<State>, key: &str) -> bool {
    let e = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing {key}"));
    e.fill.a > 0.1
}

#[test]
fn explicit_layout_buttons_highlight_active_and_preserve_focus_share_and_identity() {
    let mut rt = split_runtime(lointain::WINDOW, false);
    let orig = rt.state.b.active_split().expect("active split");
    let active_tab = rt.state.b.current().active.expect("active tab");
    // Give the split a non-50/50 share to verify layout switches preserve sizing.
    rt.state.b.resize_split(active_tab, 620).unwrap();
    rt.frame(1.0 / 60.0);

    // Side by side is active initially.
    let sbs = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(BTN_SIDE_BY_SIDE)).expect("side-by-side button");
    let stk = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(BTN_STACK)).expect("stack button");
    assert_eq!(sbs.label.as_deref(), Some("Side by side"));
    assert_eq!(stk.label.as_deref(), Some("Stack vertically"));
    assert!(is_highlighted(&rt, BTN_SIDE_BY_SIDE), "Side by side must be highlighted active");
    assert!(!is_highlighted(&rt, BTN_STACK), "Stack vertically must be inactive");

    // Clicking the already-active Side by side button is idempotent.
    click_key(&mut rt, BTN_SIDE_BY_SIDE);
    let sp = rt.state.b.active_split().expect("still split");
    assert_eq!(sp.axis, Axis::Row);
    assert_eq!(sp.share, 620, "clicking active layout preserves custom share");
    assert_eq!((sp.a, sp.b), (orig.a, orig.b), "pane identity preserved");
    assert_eq!(rt.state.b.current().active, Some(active_tab), "focus preserved");

    // Clicking Stack vertically flips to Column while preserving focus, share, and pane order.
    click_key(&mut rt, BTN_STACK);
    reveal(&mut rt);
    let sp = rt.state.b.active_split().expect("still split");
    assert_eq!(sp.axis, Axis::Column);
    assert_eq!(sp.share, 620, "stacking preserves custom share");
    assert_eq!((sp.a, sp.b), (orig.a, orig.b), "stacking preserves pane identity");
    assert_eq!(rt.state.b.current().active, Some(active_tab), "stacking preserves focus");

    assert!(!is_highlighted(&rt, BTN_SIDE_BY_SIDE), "Side by side inactive when stacked");
    assert!(is_highlighted(&rt, BTN_STACK), "Stack vertically highlighted when stacked");

    // Clicking Side by side returns to Row.
    click_key(&mut rt, BTN_SIDE_BY_SIDE);
    assert_eq!(rt.state.b.active_split().map(|s| s.axis), Some(Axis::Row));
    assert_eq!(rt.state.b.current().active, Some(active_tab));
}

#[test]
fn swap_and_separate_keep_both_tabs_open_and_preserve_active_tab() {
    let mut rt = split_runtime(lointain::WINDOW, false);
    let sp0 = rt.state.b.active_split().expect("split");
    let active_tab = rt.state.b.current().active.expect("active");

    click_key(&mut rt, BTN_SWAP);
    let sp1 = rt.state.b.active_split().expect("still split after swap");
    assert_eq!((sp1.a, sp1.b), (sp0.b, sp0.a), "swap exchanges panes");
    assert_eq!(rt.state.b.current().active, Some(active_tab), "swap keeps active tab focused");

    let count_before = rt.state.b.current().tabs.len();
    click_key(&mut rt, BTN_SEPARATE);
    assert!(rt.state.b.active_split().is_none(), "Separate tabs ends the split");
    assert_eq!(rt.state.b.current().tabs.len(), count_before, "both tabs remain open");
    assert!(rt.state.b.tab(sp0.a).is_some() && rt.state.b.tab(sp0.b).is_some(), "neither tab is closed");
    assert_eq!(rt.state.b.current().active, Some(active_tab), "active tab remains focused");
}

#[test]
fn toolbar_buttons_expose_accessible_tooltips_on_hover() {
    let mut rt = split_runtime(lointain::WINDOW, false);
    let expected = [
        (BTN_SIDE_BY_SIDE, "Side by side"),
        (BTN_STACK, "Stack vertically"),
        (BTN_SWAP, "Swap panes"),
        (BTN_SEPARATE, "Separate tabs"),
    ];
    let elems = rt.elements();
    for (key, tip) in expected {
        let info = elems.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing {key}"));
        assert_eq!(info.role, "button");
        assert_eq!(info.label.as_deref(), Some(tip));
        assert_eq!(info.help.as_deref(), Some(tip), "missing accessible tooltip on {key}");
        assert!(info.focusable, "{key} must be keyboard-focusable");
    }

    // Hovering Separate tabs and advancing past the tooltip delay surfaces the tooltip below the button.
    let (sep_rect, _) = rt.presented(BTN_SEPARATE).expect("separate button");
    rt.pointer_move(sep_rect[0] + sep_rect[2] / 2.0, sep_rect[1] + sep_rect[3] / 2.0);
    rt.frame(0.0);
    assert!(rt.help_tooltip().is_none(), "tooltip waits for hover delay");
    rt.frame(0.35);
    let (tip_text, tip_rect) = rt.help_tooltip().expect("Separate tabs tooltip visible after hover delay");
    assert_eq!(tip_text, "Separate tabs");
    assert!(tip_rect[1] >= sep_rect[1] + sep_rect[3], "tooltip sits below the toolbar button: {tip_rect:?} vs {sep_rect:?}");
}

#[test]
fn compact_air_and_private_night_fit_all_four_controls_inside_toolbar() {
    for private in [false, true] {
        let rt = split_runtime((720.0, 480.0), private);
        let (bar, _) = rt.presented(CONTROLS).expect("split controls bar");
        assert_eq!((bar[2], bar[3]), (38.0, 137.0));

        let keys = [BTN_SIDE_BY_SIDE, BTN_STACK, BTN_SWAP, BTN_SEPARATE];
        let mut prev_bottom = bar[1];
        for k in keys {
            let (r, _) = rt.presented(k).unwrap_or_else(|| panic!("missing {k}"));
            assert!(r[1] >= prev_bottom - 0.5, "{k} overlaps previous element");
            assert!(r[0] + r[2] <= bar[0] + bar[2] + 0.5, "{k} overflows toolbar right edge");
            assert!((r[2] - 30.0).abs() < 0.5 && (r[3] - 28.0).abs() < 0.5, "{k} keeps 30x28pt hit target: {r:?}");
            prev_bottom = r[1] + r[3];
            assert!(prev_bottom <= bar[1] + bar[3] + 0.5);
        }

        // Active and inactive panes remain cleanly separated by the 12pt gutter so the 1.5pt
        // outer active outline never collides with the divider grip or partner pane.
        let (pa, _) = rt.presented(PANE_A).expect("pane a");
        let (pb, _) = rt.presented(PANE_B).expect("pane b");
        assert!((pb[0] - (pa[0] + pa[2]) - 12.0).abs() < 0.6, "12pt gutter preserved in compact split");
    }
}

#[test]
fn sidebar_peek_keeps_controls_at_the_grip() {
    let mut s = State::demo();
    let tabs = s.b.current().tabs.clone();
    s.b.split(tabs[0], tabs[1], Side::Right).unwrap();
    s.bar_inline = true;
    s.sidebar = false;
    s.sidebar_shown = 0.0;
    s.peek.phase = lointain::sidebar_peek::Phase::Visible;
    let mut rt = Runtime::new(s, lointain::view::view, (960.0, 620.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0);

    assert!(rt.presented(CONTROLS).is_none());
    reveal(&mut rt);
    let (bar, _) = rt.presented(CONTROLS).unwrap();
    assert!(bar[0] > 480.0);
    for k in [BTN_SIDE_BY_SIDE, BTN_STACK, BTN_SWAP, BTN_SEPARATE] {
        let (r, _) = rt.presented(k).unwrap_or_else(|| panic!("missing {k} in sidebar peek"));
        assert!(r[0] + r[2] <= bar[0] + bar[2] + 0.5, "{k} fits inside peek toolbar");
    }
}

#[test]
fn rail_handoff_and_resize_work_in_both_orientations() {
    for stacked in [false, true] {
        let mut rt = split_runtime((900.0, 600.0), false);
        if stacked {
            click_key(&mut rt, BTN_STACK);
            reveal(&mut rt);
        }
        let (bar, _) = rt.presented(CONTROLS).expect("hover opens rail");
        let (g, _) = rt.presented(lointain::split::DIVIDER_GRIP).unwrap();
        let (x, y) = (g[0] + g[2] / 2.0, g[1] + g[3] / 2.0);
        let axis = usize::from(stacked);
        assert!(bar[axis] > [x, y][axis] + 6.0);
        rt.pointer_move(bar[0] + 12.0, bar[1] + 12.0);
        rt.frame(0.0);
        rt.frame(0.5);
        assert!(rt.presented(CONTROLS).is_some(), "moving onto a button keeps the rail open");
        rt.pointer_move(40.0, 40.0);
        rt.frame(0.0);
        rt.frame(0.4);
        rt.frame(0.4);
        assert!(rt.presented(CONTROLS).is_none());
        reveal(&mut rt);
        rt.pointer_down(x, y);
        let (dx, dy) = if stacked { (0.0, 65.0) } else { (65.0, 0.0) };
        rt.pointer_move(x + dx, y + dy);
        rt.frame(0.4);
        assert!(rt.state.divider_held);
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some(CONTROLS)));
        rt.pointer_up(x + dx, y + dy);
        rt.frame(0.1);
        assert!(rt.state.b.active_split().unwrap().share > 550);
    }
}

/// ⌘1–9 count a split pair once, like its single sidebar row: the tabs after it keep the
/// numbers they would have had if the pair were one tab, and the pair's number goes back to
/// the side used last.
#[test]
fn command_numbers_count_a_split_pair_once() {
    let mut s = State::demo();
    let tabs = s.b.current().tabs.clone();
    assert!(tabs.len() >= 3, "the demo space has three regular tabs or more");
    s.b.split(tabs[0], tabs[1], Side::Right).unwrap();
    let rows = s.visible_ordered();
    let slots = s.numbered_slots();
    assert_eq!(slots.len(), rows.len() - 1, "the pair is one number");
    let pair_slot = slots.iter().position(|t| *t == tabs[0] || *t == tabs[1]).expect("pair numbered");
    assert!(!slots.contains(&tabs[0]) || !slots.contains(&tabs[1]), "never both sides");
    assert_eq!(slots[pair_slot + 1], tabs[2], "the next tab follows the pair at once");

    // Away from the pair, then back by number: the side used last comes back.
    s.select(tabs[1]);
    s.select(tabs[2]);
    s.nth_tab(pair_slot as u8 + 1);
    assert_eq!(s.b.current().active, Some(tabs[1]), "the side used last");
    s.select(tabs[0]);
    s.select(tabs[2]);
    s.nth_tab(pair_slot as u8 + 1);
    assert_eq!(s.b.current().active, Some(tabs[0]), "now the other side");
    s.nth_tab(pair_slot as u8 + 2);
    assert_eq!(s.b.current().active, Some(tabs[2]), "the tab after the pair is one number on");

    // Next and previous tab step over the pair as one stop, from either side of it.
    s.cycle_tab(-1);
    assert_eq!(s.b.current().active, Some(tabs[0]), "previous lands on the pair, side used last");
    s.cycle_tab(1);
    assert_eq!(s.b.current().active, Some(tabs[2]), "next leaves the pair, not to its other side");
    s.select(tabs[1]);
    s.cycle_tab(1);
    assert_eq!(s.b.current().active, Some(tabs[2]), "from the right side too");

    // The pair's own number, pressed from inside the pair, walks to its other side and back.
    s.select(tabs[0]);
    s.nth_tab(pair_slot as u8 + 1);
    assert_eq!(s.b.current().active, Some(tabs[1]), "again: the other side");
    s.nth_tab(pair_slot as u8 + 1);
    assert_eq!(s.b.current().active, Some(tabs[0]), "and back");
    // A plain tab's own number leaves it where it is.
    s.select(tabs[2]);
    s.nth_tab(pair_slot as u8 + 2);
    assert_eq!(s.b.current().active, Some(tabs[2]), "a single tab stays");
}

/// "Focus other side of split" hands the keys across the pair and back; with no split in view
/// it changes nothing.
#[test]
fn focus_other_side_of_split_goes_across_and_back() {
    use lointain_core::commands::Action;
    let mut s = State::demo();
    let tabs = s.b.current().tabs.clone();
    s.b.split(tabs[0], tabs[1], Side::Right).unwrap();
    s.select(tabs[0]);
    assert_eq!(Action::from_id("split.focus_other"), Some(Action::FocusOtherSplit), "bindable by id");
    s.focus_other_split();
    assert_eq!(s.b.current().active, Some(tabs[1]), "across");
    s.focus_other_split();
    assert_eq!(s.b.current().active, Some(tabs[0]), "and back");
    s.select(tabs[2]);
    s.focus_other_split();
    assert_eq!(s.b.current().active, Some(tabs[2]), "no split here: stays put");
}

/// Scenario 11: Split View stress — rapid flip, close active half, and narrow viewport resize.
#[test]
fn scenario_11_split_view_flip_close_and_narrow_resize() {
    let mut rt = main_runtime(|_| {}, (1320.0, 860.0));
    let sp = rt.state.b.active_space;
    let t1 = rt.state.b.new_tab(sp, "https://left.example/").unwrap();
    let t2 = rt.state.b.new_tab(sp, "https://right.example/").unwrap();
    let _ = rt.state.b.select_tab(t1);
    rt.state.b.split(t1, t2, Side::Right).expect("split created");
    rt.frame(1.0 / 60.0);

    // Rapidly flip split 20 times via real Opt+Cmd+\ shortcut
    for i in 0..20 {
        send_key(&mut rt, Key::Command('\\'), Mods { cmd: true, alt: true, ..Mods::default() });
        assert_state_invariants(&rt.state, &format!("split flip {i}"));
    }

    // Open Find in split view, close active half via Cmd+W -> split must dissolve cleanly
    send_key(&mut rt, Key::Command('f'), Mods { cmd: true, ..Mods::default() });
    send_key(&mut rt, Key::Command('w'), Mods { cmd: true, ..Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.current().splits.is_empty(), "closing one split half must dissolve the split");
    assert_state_invariants(&rt.state, "scenario_11 after close");

    // Recreate split with live engine at minimum window size (720x480) -> both split panes must get real positive rects
    let (mut ns, _nr, _ng) = replay_state();
    ns.sidebar = false;
    let mut narrow = runtime_for(ns, (720.0, 480.0));
    narrow.state.open_tab("https://narrow-a.example/");
    let a = narrow.state.b.current().active.unwrap();
    narrow.state.open_tab("https://narrow-b.example/");
    let b = narrow.state.b.current().active.unwrap();
    narrow.state.b.split(a, b, Side::Right).expect("split created");
    narrow.frame(1.0 / 60.0);
    let (primary, left_rect, secondary) = lointain::split::place(&narrow.state, [0.0, 0.0, 720.0, 480.0]);
    let (_, right_rect) = secondary.expect("split must place a second pane at 720x480");
    assert!(primary.is_some());
    assert!(left_rect[2] >= 200.0 && right_rect[2] >= 200.0, "both split panes must have positive usable widths: left={left_rect:?}, right={right_rect:?}");
    assert!(
        (left_rect[0] + left_rect[2] <= right_rect[0] + 1.0) || (right_rect[0] + right_rect[2] <= left_rect[0] + 1.0),
        "split panes must not overlap: left={left_rect:?}, right={right_rect:?}"
    );
    assert_state_invariants(&narrow.state, "scenario_11 min window");
}
