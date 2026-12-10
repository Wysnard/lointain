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
    NewSpace,
    Switch(usize),
    CloseSpace(usize),
    Split(usize, usize, usize),
    Flip(usize),
    Swap(usize),
    Unsplit(usize),
    Resize(usize, u16),
    Replace(usize, usize),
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
        1 => Just(Op::NewSpace),
        1 => (0..4usize).prop_map(Op::Switch),
        1 => (0..4usize).prop_map(Op::CloseSpace),
        3 => (0..12usize, 0..12usize, 0..4usize).prop_map(|(a, b, s)| Op::Split(a, b, s)),
        1 => (0..12usize).prop_map(Op::Flip),
        1 => (0..12usize).prop_map(Op::Swap),
        1 => (0..12usize).prop_map(Op::Unsplit),
        1 => (0..12usize, 0..1200u16).prop_map(|(i, s)| Op::Resize(i, s)),
        2 => (0..12usize, 0..12usize).prop_map(|(i, j)| Op::Replace(i, j)),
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
                Op::NewSpace => { b.new_space("S"); Ok(()) }
                Op::Switch(i) => { let s = pick_space(&b, i); b.switch_space(s) }
                Op::CloseSpace(i) => { let s = pick_space(&b, i); b.close_space(s).map(|_| ()) }
            };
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
