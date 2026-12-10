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
    OpenPrivate,
    EndPrivate,
}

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
                Op::Close(i) => { let t = pick_tab(&b, i); b.close_tab(t).map(|_| assert!(b.tab(t).is_none())) }
                Op::Select(i) => { let t = pick_tab(&b, i); b.select_tab(t).map(|_| {
                    assert_eq!(b.active_tab().map(|x| x.id), Some(t));
                }) }
                Op::Move(i, to) => { let t = pick_tab(&b, i); b.move_tab(t, to) }
                Op::Pin(i) => { let t = pick_tab(&b, i); b.pin(t).map(|_| assert!(b.space(b.tab(t).unwrap().space).unwrap().pinned.contains(&t))) }
                Op::Unpin(i) => { let t = pick_tab(&b, i); b.unpin(t) }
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
