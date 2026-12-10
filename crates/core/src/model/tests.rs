use super::*;
use proptest::prelude::*;

fn three() -> (Browser, Vec<TabId>) {
    let mut b = Browser::default();
    let s = b.active_space;
    let a = b.new_tab(s, "https://a.example").unwrap();
    let c = b.new_tab(s, "https://b.example").unwrap();
    let d = b.new_tab(s, "https://c.example").unwrap();
    (b, vec![a, c, d])
}

#[test]
fn new_tab_opens_after_active_and_selects_it() {
    let (mut b, ids) = three();
    b.select_tab(ids[0]).unwrap();
    let n = b.new_tab(b.active_space, "https://n.example").unwrap();
    assert_eq!(b.current().tabs, vec![ids[0], n, ids[1], ids[2]]);
    assert_eq!(b.current().active, Some(n));
}

#[test]
fn closing_active_selects_next_then_previous() {
    let (mut b, ids) = three();
    b.select_tab(ids[1]).unwrap();
    b.close_tab(ids[1]).unwrap();
    assert_eq!(b.current().active, Some(ids[2]));
    b.close_tab(ids[2]).unwrap();
    assert_eq!(b.current().active, Some(ids[0]));
    b.close_tab(ids[0]).unwrap();
    assert_eq!(b.current().active, None);
    assert!(b.check().is_empty());
}

#[test]
fn last_space_cannot_close() {
    let mut b = Browser::default();
    assert_eq!(b.close_space(b.active_space), Err(Refused::LastSpace));
}

#[test]
fn refused_steps_change_nothing() {
    let (mut b, _) = three();
    let before = b.clone();
    assert_eq!(b.close_tab(TabId(999)), Err(Refused::NoSuchTab));
    assert_eq!(b.move_tab(before.current().tabs[0], 3), Err(Refused::IndexOutOfRange));
    assert_eq!(b.switch_space(SpaceId(999)), Err(Refused::NoSuchSpace));
    assert_eq!(b, before);
}

#[derive(Clone, Debug)]
enum Op {
    New(usize),
    Close(usize),
    Select(usize),
    Move(usize, usize),
    Pin(usize),
    Unpin(usize),
    Place(usize, usize, bool, usize),
    NewSpace,
    Switch(usize),
    CloseSpace(usize),
    Split(usize, usize, usize),
    Flip(usize),
    Swap(usize),
    Unsplit(usize),
    Resize(usize, u16),
    Replace(usize, usize),
    OpenPrivate,
    EndPrivate,
}

const SIDES: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (0..4usize).prop_map(Op::New),
        2 => (0..12usize).prop_map(Op::Close),
        2 => (0..12usize).prop_map(Op::Select),
        1 => (0..12usize, 0..8usize).prop_map(|(a, b)| Op::Move(a, b)),
        1 => (0..12usize).prop_map(Op::Pin),
        1 => (0..12usize).prop_map(Op::Unpin),
        3 => (0..12usize, 0..4usize, any::<bool>(), 0..8usize).prop_map(|(t, s, p, i)| Op::Place(t, s, p, i)),
        1 => Just(Op::NewSpace),
        1 => (0..4usize).prop_map(Op::Switch),
        1 => (0..4usize).prop_map(Op::CloseSpace),
        3 => (0..12usize, 0..12usize, 0..4usize).prop_map(|(a, b, s)| Op::Split(a, b, s)),
        1 => (0..12usize).prop_map(Op::Flip),
        1 => (0..12usize).prop_map(Op::Swap),
        1 => (0..12usize).prop_map(Op::Unsplit),
        1 => (0..12usize, 0..1200u16).prop_map(|(i, s)| Op::Resize(i, s)),
        2 => (0..12usize, 0..12usize).prop_map(|(i, j)| Op::Replace(i, j)),
        1 => Just(Op::OpenPrivate),
        1 => Just(Op::EndPrivate),
    ]
}

fn pick_tab(b: &Browser, i: usize) -> TabId {
    // Includes one id that never exists so refusals get exercised.
    let ids: Vec<TabId> = b.tabs.keys().copied().chain([TabId(10_000)]).collect();
    ids[i % ids.len()]
}
fn pick_space(b: &Browser, i: usize) -> SpaceId {
    let ids: Vec<SpaceId> = b.spaces.iter().map(|s| s.id).chain([SpaceId(10_000)]).collect();
    ids[i % ids.len()]
}

/// The spec's precondition for `place_tab`: the tab and space exist and `at` is within the
/// target list counted without the tab.
fn place_allowed(b: &Browser, t: TabId, s: SpaceId, pinned: bool, at: usize) -> bool {
    let (Some(tab), Some(sp)) = (b.tab(t), b.space(s)) else { return false };
    // No tab crosses the private line.
    if b.space(tab.space).unwrap().private != sp.private {
        return false;
    }
    let list = if pinned { &sp.pinned } else { &sp.tabs };
    at <= list.len() - usize::from(list.contains(&t))
}

/// The spec's postconditions for `place_tab`, from the state before and after.
fn placed(before: &Browser, after: &Browser, t: TabId, s: SpaceId, pinned: bool, at: usize) {
    let from = before.tab(t).unwrap().space;
    let sp = after.space(s).unwrap();
    let list = if pinned { &sp.pinned } else { &sp.tabs };
    assert_eq!(list.get(at), Some(&t), "the tab sits at the index it was dropped on");
    assert_eq!(after.tab(t).unwrap().space, s, "the tab says it is in the target space");
    assert_eq!(after.active_space, before.active_space, "a drop never switches space");
    assert_eq!(after.tabs.len(), before.tabs.len(), "no tab made or lost");
    // Every other tab keeps its list and its order relative to the others.
    for (bs, as_) in before.spaces.iter().zip(&after.spaces) {
        let strip = |l: &Vec<TabId>| l.iter().copied().filter(|x| *x != t).collect::<Vec<_>>();
        assert_eq!(strip(&bs.pinned), strip(&as_.pinned), "other pins keep their order");
        assert_eq!(strip(&bs.tabs), strip(&as_.tabs), "other tabs keep their order");
    }
    for (bs, as_) in before.spaces.iter().zip(&after.spaces) {
        let src_left = bs.id == from && from != s;
        let dst_empty = as_.id == s && from != s && bs.active.is_none();
        if src_left && bs.active == Some(t) {
            assert_ne!(as_.active, Some(t), "the space it left no longer shows it");
            assert_eq!(as_.active.is_none(), as_.pinned.is_empty() && as_.tabs.is_empty(), "the space it left picks a neighbour when it has one");
        } else if dst_empty {
            assert_eq!(as_.active, Some(t), "a space with nothing selected selects the tab that lands");
        } else {
            assert_eq!(as_.active, bs.active, "every other space keeps its active tab");
        }
    }
}

#[test]
fn placing_reorders_pins_unpins_and_moves_between_spaces() {
    let (mut b, ids) = three();
    let home = b.active_space;
    // Reorder: the last tab to the top.
    b.place_tab(ids[2], home, false, 0).unwrap();
    assert_eq!(b.current().tabs, vec![ids[2], ids[0], ids[1]]);
    // Down by one: index counts the list without the tab.
    b.place_tab(ids[2], home, false, 1).unwrap();
    assert_eq!(b.current().tabs, vec![ids[0], ids[2], ids[1]]);
    // Pin at a slot, then unpin to the end.
    b.place_tab(ids[1], home, true, 0).unwrap();
    b.place_tab(ids[0], home, true, 0).unwrap();
    assert_eq!(b.current().pinned, vec![ids[0], ids[1]]);
    assert_eq!(b.current().tabs, vec![ids[2]]);
    b.place_tab(ids[0], home, false, 1).unwrap();
    assert_eq!(b.current().pinned, vec![ids[1]]);
    assert_eq!(b.current().tabs, vec![ids[2], ids[0]]);
    // Move the active tab to another space: the neighbour takes over here, it becomes active
    // there (nothing was), and we stay in this space.
    let work = b.new_space("Work");
    b.switch_space(home).unwrap();
    b.select_tab(ids[2]).unwrap();
    b.place_tab(ids[2], work, false, 0).unwrap();
    assert_eq!(b.active_space, home);
    assert_eq!(b.current().active, Some(ids[0]));
    assert_eq!(b.space(work).unwrap().tabs, vec![ids[2]]);
    assert_eq!(b.space(work).unwrap().active, Some(ids[2]));
    assert_eq!(b.tab(ids[2]).unwrap().space, work);
    assert!(b.check().is_empty());
}

#[test]
fn placing_out_of_range_or_unknown_changes_nothing() {
    let (mut b, ids) = three();
    let home = b.active_space;
    let before = b.clone();
    // Three tabs: without the tab itself the list has 2, so 2 is the end and 3 is past it.
    assert_eq!(b.place_tab(ids[0], home, false, 3), Err(Refused::IndexOutOfRange));
    assert_eq!(b.place_tab(ids[0], home, true, 1), Err(Refused::IndexOutOfRange));
    assert_eq!(b.place_tab(TabId(999), home, false, 0), Err(Refused::NoSuchTab));
    assert_eq!(b.place_tab(ids[0], SpaceId(999), false, 0), Err(Refused::NoSuchSpace));
    assert_eq!(b, before);
    b.place_tab(ids[0], home, false, 2).unwrap();
    assert_eq!(b.current().tabs, vec![ids[1], ids[2], ids[0]]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]
    #[test]
    fn invariants_hold_and_refusals_are_noops(ops in prop::collection::vec(op(), 1..60)) {
        let mut b = Browser::default();
        for op in ops {
            let before = b.clone();
            let r: Result<(), Refused> = match op {
                Op::New(s) => { let s = pick_space(&b, s); b.new_tab(s, "https://x.example").map(|id| {
                    // postcondition: the new tab is active in its space and that space is current
                    assert_eq!(b.current().active, Some(id));
                }) }
                Op::Close(i) => { let t = pick_tab(&b, i); b.close_tab(t).map(|_| {
                    assert!(b.tab(t).is_none());
                    // postcondition: no split still holds a closed tab
                    assert!(b.spaces.iter().all(|s| s.split_of(t).is_none()));
                }) }
                Op::Split(i, j, side) => { let (x, y) = (pick_tab(&b, i), pick_tab(&b, j)); let side = SIDES[side]; b.split(x, y, side).map(|_| {
                    // postcondition: the dropped tab is active and the pair is what shows
                    let sp = b.active_split().expect("split shows");
                    assert_eq!(b.current().active, Some(y));
                    assert_eq!(sp.axis, side.axis());
                    assert_eq!(if side.first() { (sp.a, sp.b) } else { (sp.b, sp.a) }, (y, x));
                }) }
                Op::Flip(i) => { let t = pick_tab(&b, i); let was = b.tab(t).and_then(|x| b.space(x.space)).and_then(|s| s.split_of(t)).copied();
                    b.flip_split(t).map(|_| {
                        let now = *b.space(b.tab(t).unwrap().space).unwrap().split_of(t).unwrap();
                        let was = was.unwrap();
                        assert_eq!((now.a, now.b, now.axis), (was.a, was.b, was.axis.flipped()));
                    }) }
                Op::Swap(i) => { let t = pick_tab(&b, i); b.swap_split(t) }
                Op::Replace(i, j) => { let (k, n) = (pick_tab(&b, i), pick_tab(&b, j)); b.replace_in_split(k, n).map(|_| {
                    // postcondition: the kept tab and the dropped one are the pair, the dropped one has the keys
                    let sp = b.active_split().expect("still split");
                    assert!(sp.has(k) && sp.has(n));
                    assert_eq!(b.current().active, Some(n));
                }) }
                Op::Resize(i, share) => { let t = pick_tab(&b, i); b.resize_split(t, share).map(|_| {
                    let sp = *b.space(b.tab(t).unwrap().space).unwrap().split_of(t).unwrap();
                    assert_eq!(sp.share, share.clamp(Split::MIN, Split::MAX));
                }) }
                Op::Unsplit(i) => { let t = pick_tab(&b, i); b.unsplit(t).map(|_| assert!(b.space(b.tab(t).unwrap().space).unwrap().split_of(t).is_none())) }
                Op::Select(i) => { let t = pick_tab(&b, i); b.select_tab(t).map(|_| {
                    assert_eq!(b.active_tab().map(|x| x.id), Some(t));
                }) }
                Op::Move(i, to) => { let t = pick_tab(&b, i); b.move_tab(t, to) }
                Op::Pin(i) => { let t = pick_tab(&b, i); b.pin(t).map(|_| assert!(b.space(b.tab(t).unwrap().space).unwrap().pinned.contains(&t))) }
                Op::Unpin(i) => { let t = pick_tab(&b, i); b.unpin(t) }
                Op::Place(i, s, pinned, at) => { let t = pick_tab(&b, i); let s = pick_space(&b, s); let r = b.place_tab(t, s, pinned, at); prop_assert_eq!(r.is_ok(), place_allowed(&before, t, s, pinned, at), "place_tab refused what the spec allows, or took what it forbids"); r.map(|_| placed(&before, &b, t, s, pinned, at)) }
                Op::NewSpace => { b.new_space("S"); Ok(()) }
                Op::Switch(i) => { let s = pick_space(&b, i); b.switch_space(s) }
                Op::CloseSpace(i) => { let s = pick_space(&b, i); b.close_space(s).map(|_| ()) }
                Op::OpenPrivate => {
                    let from = b.active_space;
                    let had = b.private_space();
                    let (p, new) = b.open_private("Private");
                    // a new session only when none was open, else the same space again
                    assert_eq!(new, had.is_none());
                    if let Some(h) = had { assert_eq!(p, h); }
                    // postcondition: in the one private space, coming back to a normal one
                    assert!(b.in_private() && b.private_space() == Some(p));
                    assert!(b.private_return.is_some_and(|r| b.space(r).is_some_and(|s| !s.private)));
                    if !b.space(from).unwrap().private { assert_eq!(b.private_return, Some(from)); }
                    Ok(())
                }
                Op::EndPrivate => {
                    let back = b.private_return;
                    let (was_in, was_at) = (b.in_private(), b.active_space);
                    b.end_private().map(|closed| {
                        // postcondition: no private space or tab is left, and it went back
                        assert!(b.private_space().is_none() && !b.in_private());
                        assert!(closed.iter().all(|t| b.tab(*t).is_none()));
                        assert!(b.tabs.keys().all(|t| !b.is_private(*t)));
                        // from inside, back where it was opened from; from outside, nowhere new
                        if !was_in { assert_eq!(b.active_space, was_at); }
                        else if let Some(r) = back.filter(|r| b.space(*r).is_some()) { assert_eq!(b.active_space, r); }
                        assert!(b.private_return.is_none());
                    })
                }
            };
            // invariant: what a session save holds never includes the private space
            let saved = crate::session::save(&b, &[]);
            prop_assert_eq!(saved.spaces.len(), b.spaces.iter().filter(|s| !s.private).count());
            prop_assert!(saved.active_space < saved.spaces.len());
            if r.is_err() {
                prop_assert_eq!(&b, &before, "refused step changed state");
            }
            let bad = b.check();
            prop_assert!(bad.is_empty(), "invariants broken: {:?}", bad);
        }
    }
}

#[test]
fn closing_everything_empties_the_space() {
    // Liveness: repeatedly closing the active tab ends with an empty space.
    let (mut b, _) = three();
    let mut guard = 0;
    while let Some(t) = b.current().active {
        b.close_tab(t).unwrap();
        guard += 1;
        assert!(guard < 10);
    }
    assert!(b.current().tabs.is_empty());
}

#[test]
fn nudging_a_tab_moves_it_one_place_and_stops_at_the_ends() {
    let (mut b, _) = three();
    let order = b.current().tabs.clone();
    b.nudge_tab(order[0], 1).unwrap();
    assert_eq!(b.current().tabs, vec![order[1], order[0], order[2]]);
    b.nudge_tab(order[0], -1).unwrap();
    assert_eq!(b.current().tabs, order);
    let before = b.clone();
    assert_eq!(b.nudge_tab(order[0], -1), Err(Refused::IndexOutOfRange));
    assert_eq!(b.nudge_tab(order[2], 1), Err(Refused::IndexOutOfRange));
    assert_eq!(b, before);
}

#[test]
fn a_split_pairs_two_tabs_and_closing_either_ends_it() {
    let (mut b, ids) = three();
    b.split(ids[0], ids[2], Side::Right).unwrap();
    let sp = b.active_split().unwrap();
    assert_eq!((sp.a, sp.b, sp.axis), (ids[0], ids[2], Axis::Row));
    assert_eq!(b.current().active, Some(ids[2]), "the dropped tab takes the keys");
    // Selecting the partner shows the same pair; a third tab shows alone.
    b.select_tab(ids[0]).unwrap();
    assert_eq!(b.active_split(), Some(sp));
    b.select_tab(ids[1]).unwrap();
    assert_eq!(b.active_split(), None);
    // A third tab dropped on a split's tab replaces its partner (two panes, never three).
    b.split(ids[0], ids[1], Side::Top).unwrap();
    assert_eq!(b.current().splits.len(), 1);
    let sp = b.active_split().unwrap();
    assert_eq!((sp.a, sp.b, sp.axis), (ids[1], ids[0], Axis::Column));
    b.close_tab(ids[1]).unwrap();
    assert!(b.current().splits.is_empty());
    assert_eq!(b.current().active, Some(ids[0]), "the partner keeps the screen, not the next tab in the list");
    assert!(b.check().is_empty());
}

#[test]
fn refused_split_steps_change_nothing() {
    let (mut b, ids) = three();
    let w = b.new_space("Work");
    let other = b.new_tab(w, "https://w.example").unwrap();
    let before = b.clone();
    assert_eq!(b.split(ids[0], ids[0], Side::Left), Err(Refused::SameTab));
    assert_eq!(b.split(ids[0], other, Side::Left), Err(Refused::OtherSpace));
    assert_eq!(b.flip_split(ids[0]), Err(Refused::NotSplit));
    assert_eq!(b.unsplit(ids[0]), Err(Refused::NotSplit));
    assert_eq!(b.swap_split(TabId(999)), Err(Refused::NoSuchTab));
    assert_eq!(b, before);
}

#[test]
fn a_tab_dropped_on_a_split_replaces_the_page_it_lands_on() {
    let (mut b, ids) = three();
    b.split(ids[0], ids[1], Side::Right).unwrap();
    b.resize_split(ids[0], 300).unwrap();
    // ids[2] dropped on ids[1]'s half: ids[0] keeps the left and its share.
    b.replace_in_split(ids[0], ids[2]).unwrap();
    let sp = b.active_split().unwrap();
    assert_eq!((sp.a, sp.b, sp.share), (ids[0], ids[2], 300));
    assert_eq!(b.current().active, Some(ids[2]));
    assert!(b.current().split_of(ids[1]).is_none(), "the replaced tab is on its own again");
    // The partner dropped on the other half: they swap.
    b.replace_in_split(ids[2], ids[0]).unwrap();
    let sp = b.active_split().unwrap();
    assert_eq!((sp.a, sp.b, sp.share), (ids[2], ids[0], 700));
    assert!(b.check().is_empty());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]
    /// Liveness of a drop: from any state, any drop the model takes can be put back by one more
    /// drop, and every list is then as it was (no drop strands a tab or scrambles the others).
    #[test]
    fn every_drop_can_be_undone_by_one_drop(ops in prop::collection::vec(op(), 1..40), t in 0..12usize, s in 0..4usize, pinned in any::<bool>(), at in 0..8usize) {
        let mut b = Browser::default();
        for op in ops {
            let _ = match op {
                Op::New(s) => { let s = pick_space(&b, s); b.new_tab(s, "https://x.example").map(|_| ()) }
                Op::Close(i) => { let t = pick_tab(&b, i); b.close_tab(t) }
                Op::Select(i) => { let t = pick_tab(&b, i); b.select_tab(t) }
                Op::Move(i, to) => { let t = pick_tab(&b, i); b.move_tab(t, to) }
                Op::Pin(i) => { let t = pick_tab(&b, i); b.pin(t) }
                Op::Unpin(i) => { let t = pick_tab(&b, i); b.unpin(t) }
                Op::Place(i, s, p, at) => { let t = pick_tab(&b, i); let s = pick_space(&b, s); b.place_tab(t, s, p, at) }
                Op::NewSpace => { b.new_space("S"); Ok(()) }
                Op::Switch(i) => { let s = pick_space(&b, i); b.switch_space(s) }
                Op::CloseSpace(i) => { let s = pick_space(&b, i); b.close_space(s).map(|_| ()) }
                Op::OpenPrivate => { b.open_private("Private"); Ok(()) }
                Op::EndPrivate => b.end_private().map(|_| ()),
                Op::Split(i, j, side) => { let (x, y) = (pick_tab(&b, i), pick_tab(&b, j)); b.split(x, y, SIDES[side]) }
                Op::Flip(i) => { let t = pick_tab(&b, i); b.flip_split(t) }
                Op::Swap(i) => { let t = pick_tab(&b, i); b.swap_split(t) }
                Op::Unsplit(i) => { let t = pick_tab(&b, i); b.unsplit(t) }
                Op::Resize(i, share) => { let t = pick_tab(&b, i); b.resize_split(t, share) }
                Op::Replace(i, j) => { let (k, n) = (pick_tab(&b, i), pick_tab(&b, j)); b.replace_in_split(k, n) }
            };
        }
        let tab = pick_tab(&b, t);
        let space = pick_space(&b, s);
        let Some(home) = b.tab(tab).map(|x| x.space) else { return Ok(()) };
        let sp = b.space(home).unwrap();
        let (was_pinned, was_at) = match sp.pinned.iter().position(|x| *x == tab) {
            Some(i) => (true, i),
            None => (false, sp.tabs.iter().position(|x| *x == tab).unwrap()),
        };
        let lists = |b: &Browser| b.spaces.iter().map(|s| (s.id, s.pinned.clone(), s.tabs.clone())).collect::<Vec<_>>();
        let before = lists(&b);
        if b.place_tab(tab, space, pinned, at).is_ok() {
            prop_assert!(b.place_tab(tab, home, was_pinned, was_at).is_ok(), "the way back was refused");
            prop_assert_eq!(lists(&b), before);
            prop_assert!(b.check().is_empty());
        }
    }
}

/// The space a tab leaves picks the same neighbour closing it would (the next, else the
/// previous), not just any tab.
#[test]
fn moving_the_active_tab_away_selects_the_close_neighbour() {
    let (mut b, ids) = three();
    let home = b.active_space;
    let work = b.new_space("Work");
    b.switch_space(home).unwrap();
    b.select_tab(ids[1]).unwrap();
    let mut closed = b.clone();
    closed.close_tab(ids[1]).unwrap();
    b.place_tab(ids[1], work, false, 0).unwrap();
    assert_eq!(b.current().active, Some(ids[2]));
    assert_eq!(b.current().active, closed.current().active);
}

/// A reorder in a space with nothing selected (a restored session can have that) selects
/// nothing: only a tab arriving from another space is selected there.
#[test]
fn a_reorder_selects_nothing() {
    let (mut b, ids) = three();
    let home = b.active_space;
    b.spaces[0].active = None;
    b.place_tab(ids[2], home, false, 0).unwrap();
    assert_eq!(b.current().active, None);
    b.place_tab(ids[0], home, true, 0).unwrap();
    assert_eq!(b.current().active, None);
}

#[test]
fn a_space_takes_a_palette_colour_or_its_own_and_refuses_a_bad_one() {
    let mut b = Browser::default();
    let s = b.active_space;
    let theme = crate::theme::Theme::default_theme();
    b.set_color(s, SpaceColor::Own("#A1B2C3".into())).unwrap();
    assert_eq!(b.current().color(&theme), "#A1B2C3");
    b.set_color(s, SpaceColor::Palette(2)).unwrap();
    assert_eq!((b.current().hue, b.current().color.clone()), (2, None), "a palette pick clears its own colour");
    assert_eq!(b.current().color(&theme), theme.space_color(2));
    let before = b.clone();
    for bad in ["red", "#12", "#GGGGGG", "A1B2C3", "#A1B2C3FF"] {
        assert_eq!(b.set_color(s, SpaceColor::Own(bad.into())), Err(Refused::BadColor), "{bad}");
    }
    assert_eq!(b.set_color(SpaceId(999), SpaceColor::Palette(0)), Err(Refused::NoSuchSpace));
    assert_eq!(b, before, "a refused colour leaves the state alone");
}
