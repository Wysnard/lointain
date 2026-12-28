use super::*;
use crate::shelf::ShelfId;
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
    MoveTabs(usize, usize, usize),
    CloseSpace(usize),
    Split(usize, usize, usize),
    Flip(usize),
    Swap(usize),
    Unsplit(usize),
    Resize(usize, u16),
    Replace(usize, usize),
    OpenPrivate,
    EndPrivate,
    /// A folder of tab `i` in its space (kept or regular), or an agent's empty one.
    NewFolder(usize, bool),
    AgentFolder(usize),
    TabInFolder(usize),
    ConvertFolder(usize, bool),
    ArchiveFolder(usize),
    RestoreFolder(usize, usize),
    DuplicateFolder(usize),
    SplitInFolder(usize),
    RemoveFolder(usize),
    HandBack(usize),
    Keep(usize),
    Release(usize),
    Nudge(usize, bool),
    ArchiveSpace(usize),
    /// Undo of a restore: under an id of its own, or a new one.
    ArchiveSpaceAs(usize, bool),
    RestoreSpace(usize),
    DeleteArchivedSpace(usize),
    DeleteArchivedFolder(usize),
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
        1 => (0..12usize, 0..12usize, 0..4usize).prop_map(|(a, b, s)| Op::MoveTabs(a, b, s)),
        1 => (0..4usize).prop_map(Op::CloseSpace),
        3 => (0..12usize, 0..12usize, 0..4usize).prop_map(|(a, b, s)| Op::Split(a, b, s)),
        1 => (0..12usize).prop_map(Op::Flip),
        1 => (0..12usize).prop_map(Op::Swap),
        1 => (0..12usize).prop_map(Op::Unsplit),
        1 => (0..12usize, 0..1200u16).prop_map(|(i, s)| Op::Resize(i, s)),
        2 => (0..12usize, 0..12usize).prop_map(|(i, j)| Op::Replace(i, j)),
        1 => Just(Op::OpenPrivate),
        1 => Just(Op::EndPrivate),
        2 => (0..12usize, any::<bool>()).prop_map(|(t, k)| Op::NewFolder(t, k)),
        1 => (0..4usize).prop_map(Op::AgentFolder),
        1 => (0..6usize).prop_map(Op::TabInFolder),
        1 => (0..6usize, any::<bool>()).prop_map(|(f, k)| Op::ConvertFolder(f, k)),
        1 => (0..6usize).prop_map(Op::ArchiveFolder),
        1 => (0..4usize, 0..4usize).prop_map(|(a, s)| Op::RestoreFolder(a, s)),
        1 => (0..6usize).prop_map(Op::DuplicateFolder),
        1 => (0..6usize).prop_map(Op::SplitInFolder),
        1 => (0..6usize).prop_map(Op::RemoveFolder),
        1 => (0..6usize).prop_map(Op::HandBack),
        1 => (0..12usize).prop_map(Op::Keep),
        1 => (0..12usize).prop_map(Op::Release),
        1 => (0..12usize, any::<bool>()).prop_map(|(t, down)| Op::Nudge(t, down)),
        1 => (0..4usize).prop_map(Op::ArchiveSpace),
        1 => (0..4usize, any::<bool>()).prop_map(|(s, own)| Op::ArchiveSpaceAs(s, own)),
        1 => (0..4usize).prop_map(Op::RestoreSpace),
        1 => (0..4usize).prop_map(Op::DeleteArchivedSpace),
        1 => (0..4usize).prop_map(Op::DeleteArchivedFolder),
    ]
}

/// A folder anywhere, by index, with one that never exists (in a real space) for refusals.
fn pick_folder(b: &Browser, i: usize) -> (SpaceId, FolderId) {
    let all: Vec<(SpaceId, FolderId)> = b.spaces.iter().flat_map(|s| s.folders.iter().map(move |f| (s.id, f.id))).chain([(b.active_space, FolderId(10_000))]).collect();
    all[i % all.len()]
}

/// An archive by index, with one that never exists for refusals.
fn pick_archive(ids: impl Iterator<Item = ArchiveId>, i: usize) -> ArchiveId {
    let ids: Vec<ArchiveId> = ids.chain([ArchiveId(10_000)]).collect();
    ids[i % ids.len()]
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
            // Any open tab is a neighbour: pinned, loose, kept or in a folder.
            let none_open = as_.ordered().all(|x| !after.tab(x).is_some_and(|t| t.open));
            assert_eq!(as_.active.is_none(), none_open, "the space it left picks a neighbour when it has one");
        } else if dst_empty {
            // A closed kept link (a duplicated kept folder's) lands without being selected.
            let want = after.tab(t).unwrap().open.then_some(t);
            assert_eq!(as_.active, want, "a space with nothing selected selects the tab that lands, when it is open");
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
                Op::Switch(i) => { let s = pick_space(&b, i); b.switch_space(s).map(|_| {
                    // postcondition: stepping into the private session remembers where from
                    if !before.in_private() && b.in_private() { assert_eq!(b.private_return, Some(before.active_space)); }
                }) }
                Op::MoveTabs(i, j, s) => { let (x, y) = (pick_tab(&b, i), pick_tab(&b, j)); let s = pick_space(&b, s); let ids = if x == y { vec![x] } else { vec![x, y] }; b.move_tabs_to_space(&ids, s) }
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
                Op::NewFolder(i, kept) => { let t = pick_tab(&b, i); match b.tab(t).map(|x| x.space) {
                    Some(s) => b.create_folder(s, &format!("F{}", b.tabs.len()), if kept { Section::Kept } else { Section::Regular }, &[t]).map(|_| ()),
                    None => Err(Refused::NoSuchTab),
                } }
                Op::AgentFolder(s) => { let s = pick_space(&b, s); b.create_agent_folder(s, "Run", "agent").map(|f| {
                    let sp = b.space(s).unwrap();
                    assert!(sp.folder(f).unwrap().owner.is_some() && sp.folder(f).unwrap().section == Section::Regular);
                }) }
                Op::TabInFolder(f) => { let (s, f) = pick_folder(&b, f); let active = b.space(s).and_then(|x| x.active); b.new_tab_in_folder(s, f, "https://y.example").map(|t| {
                    // postcondition: last in the folder, and the person's tab stays selected
                    assert_eq!(b.space(s).unwrap().folder(f).unwrap().tabs.last(), Some(&t));
                    assert_eq!(b.space(s).unwrap().active, active);
                }) }
                Op::ConvertFolder(f, kept) => { let (s, f) = pick_folder(&b, f); b.convert_folder(s, f, if kept { Section::Kept } else { Section::Regular }) }
                Op::ArchiveFolder(f) => { let (s, f) = pick_folder(&b, f); let n = b.archived_folders.len(); b.archive_folder(s, f, 1).map(|(_, gone)| {
                    assert!(gone.iter().all(|t| b.tab(*t).is_none()));
                    assert_eq!(b.archived_folders.len(), n + 1);
                }) }
                Op::RestoreFolder(a, s) => { let s = pick_space(&b, s);
                    let ids: Vec<ArchiveId> = b.archived_folders.iter().map(|a| a.id).chain([ArchiveId(10_000)]).collect();
                    let aid = ids[a % ids.len()];
                    let want = b.archived_folders.iter().find(|x| x.id == aid).map(|x| x.folder.tabs.iter().map(|t| t.url.clone()).collect::<Vec<_>>());
                    b.restore_archived_folder(aid, s).map(|(into, f, tabs)| {
                        // postcondition: the same addresses, in order, in a normal space
                        let urls: Vec<String> = tabs.iter().map(|t| b.tab(*t).unwrap().url.clone()).collect();
                        assert_eq!(Some(urls), want);
                        assert!(!b.space(into).unwrap().private && b.space(into).unwrap().folder(f).is_some());
                    }) }
                Op::DuplicateFolder(f) => { let (s, f) = pick_folder(&b, f); b.duplicate_folder(s, f).map(|_| ()) }
                Op::SplitInFolder(f) => { let (s, f) = pick_folder(&b, f); b.split_in_folder(s, f).map(|(x, y)| {
                    let fold = b.space(s).unwrap().folder(f).unwrap();
                    assert!(fold.tabs.contains(&x) && fold.tabs.contains(&y));
                    assert!(b.space(s).unwrap().split_of(x).is_some_and(|sp| sp.has(y)));
                }) }
                Op::RemoveFolder(f) => { let (s, f) = pick_folder(&b, f); b.remove_folder_and_tabs(s, f).map(|gone| assert!(gone.iter().all(|t| b.tab(*t).is_none()))) }
                Op::HandBack(f) => { let (s, f) = pick_folder(&b, f); b.hand_back_folder(s, f) }
                Op::Keep(i) => { let t = pick_tab(&b, i); b.keep_tab(t).map(|_| assert!(b.space(b.tab(t).unwrap().space).unwrap().is_preserved(t))) }
                Op::Release(i) => { let t = pick_tab(&b, i); b.release_tab(t).map(|_| assert!(!b.space(b.tab(t).unwrap().space).unwrap().is_preserved(t))) }
                Op::Nudge(i, down) => { let t = pick_tab(&b, i); b.nudge_tab(t, if down { 1 } else { -1 }) }
                Op::ArchiveSpace(i) => { let s = pick_space(&b, i); let n = b.archived.len(); b.archive_space(s, 1).map(|(_, closed, _)| {
                    assert!(b.space(s).is_none() && closed.iter().all(|t| b.tab(*t).is_none()));
                    assert_eq!(b.archived.len(), n + 1);
                }) }
                Op::ArchiveSpaceAs(i, own) => { let s = pick_space(&b, i); let id = ArchiveId(if own { b.next_id + 3 } else { 0 }); b.archive_space_with_id(s, id, 1, Some(0)).map(|closed| {
                    assert!(b.space(s).is_none() && closed.iter().all(|t| b.tab(*t).is_none()));
                    assert!(!own || b.archived[0].id == id);
                }) }
                Op::RestoreSpace(a) => { let a = pick_archive(b.archived.iter().map(|a| a.id), a); b.restore_archived_space(a).map(|s| {
                    assert_eq!(b.active_space, s);
                    assert!(b.archived_space(a).is_none());
                }) }
                Op::DeleteArchivedSpace(a) => { let a = pick_archive(b.archived.iter().map(|a| a.id), a); b.delete_archived_space(a).map(|_| assert!(b.archived_space(a).is_none())) }
                Op::DeleteArchivedFolder(a) => { let a = pick_archive(b.archived_folders.iter().map(|a| a.id), a); b.delete_archived_folder(a).map(|_| assert!(b.archived_folders.iter().all(|f| f.id != a))) }
            };
            // invariant: no tab ever crosses between the private session and a normal space
            for id in b.tabs.keys().filter(|id| before.tab(**id).is_some()) {
                prop_assert_eq!(b.is_private(*id), before.is_private(*id), "{:?} crossed the private line", id);
            }
            // and whenever a private tab or folder is there, no step takes it out (rare by chance alone)
            if let Some(p) = b.private_space() {
                let out = b.spaces.iter().find(|s| !s.private).unwrap().id;
                let mut c = b.clone();
                if let Some(t) = b.space(p).unwrap().ordered().next() {
                    prop_assert_eq!(c.move_tabs_to_space(&[t], out), Err(Refused::AcrossPrivate));
                }
                if let Some(f) = b.space(p).unwrap().folders.first() {
                    prop_assert_eq!(c.archive_folder(p, f.id, 1).map(|_| ()), Err(Refused::AcrossPrivate));
                }
                prop_assert_eq!(&c, &b);
            }
            // invariant: what a session save holds never includes the private space
            let saved = crate::session::save(&b);
            prop_assert_eq!(saved.spaces.len(), b.spaces.iter().filter(|s| !s.private).count());
            prop_assert!(saved.active_space < saved.spaces.len());
            if r.is_err() {
                prop_assert_eq!(&b, &before, "refused step changed state");
            }
            let bad = b.check();
            prop_assert!(bad.is_empty(), "invariants broken: {:?}", bad);
            // invariant: folders' colours, owners and the folder archive survive a save
            let r = crate::session::restore(&saved).expect("a save restores");
            // A run cannot outlive a restart: the owner comes back handed back, by the same agent.
            let norm = |b: &Browser| -> Vec<(String, Section, Option<SpaceColor>, Option<String>, usize)> {
                b.spaces.iter().filter(|s| !s.private).flat_map(|s| s.folders.iter().map(|f| (f.name.clone(), f.section, f.color.clone(), f.owner.as_ref().map(|o| o.agent.clone()), f.tabs.len()))).collect()
            };
            prop_assert!(r.spaces.iter().flat_map(|s| s.folders.iter()).all(|f| f.owner.as_ref().is_none_or(|o| o.done)));
            let (mut want, mut got) = (norm(&b), norm(&r));
            want.sort_by(|a, b| a.0.cmp(&b.0));
            got.sort_by(|a, b| a.0.cmp(&b.0));
            prop_assert_eq!(got, want);
            prop_assert_eq!(r.archived_folders.len(), b.archived_folders.len());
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
                Op::MoveTabs(i, j, s) => { let (x, y) = (pick_tab(&b, i), pick_tab(&b, j)); let s = pick_space(&b, s); let ids = if x == y { vec![x] } else { vec![x, y] }; b.move_tabs_to_space(&ids, s) }
                Op::CloseSpace(i) => { let s = pick_space(&b, i); b.close_space(s).map(|_| ()) }
                Op::OpenPrivate => { b.open_private("Private"); Ok(()) }
                Op::EndPrivate => b.end_private().map(|_| ()),
                Op::Split(i, j, side) => { let (x, y) = (pick_tab(&b, i), pick_tab(&b, j)); b.split(x, y, SIDES[side]) }
                Op::Flip(i) => { let t = pick_tab(&b, i); b.flip_split(t) }
                Op::Swap(i) => { let t = pick_tab(&b, i); b.swap_split(t) }
                Op::Unsplit(i) => { let t = pick_tab(&b, i); b.unsplit(t) }
                Op::Resize(i, share) => { let t = pick_tab(&b, i); b.resize_split(t, share) }
                Op::Replace(i, j) => { let (k, n) = (pick_tab(&b, i), pick_tab(&b, j)); b.replace_in_split(k, n) }
                // Folders hold tabs this drop check does not place (pinned and loose tabs only).
                _ => Ok(()),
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

#[test]
fn default_first_space_is_grey_while_work_reading_and_blue_stay_intact() {
    let theme = crate::theme::Theme::default_theme();
    let mut b = Browser::first_run(&["Personal".into(), "Work".into(), "Reading".into()]);
    assert_eq!(b.spaces[0].hue, crate::theme::DEFAULT_SPACE_HUE);
    assert_eq!(b.spaces[0].color(&theme), "#C8C8C8", "Personal defaults to neutral Grey");
    assert_eq!(b.spaces[1].hue, 1);
    assert_eq!(b.spaces[1].color(&theme), "#E7A3B1", "Work stays Pink");
    assert_eq!(b.spaces[2].hue, 2);
    assert_eq!(b.spaces[2].color(&theme), "#8CCB9B", "Reading stays Green");
    // Blue stays explicitly selectable at palette index 0 without shifting other Spaces.
    let personal = b.spaces[0].id;
    b.set_color(personal, SpaceColor::Palette(0)).unwrap();
    assert_eq!(b.spaces[0].color(&theme), "#8FB3E6");
    assert_eq!(b.spaces[1].color(&theme), "#E7A3B1");
    assert_eq!(b.spaces[2].color(&theme), "#8CCB9B");
}

#[test]
fn markers_lifecycle_original_url_close_page_lazy_reopen_and_split() {
    let mut b = Browser::new("Dolomites");
    let s = b.active_space;
    let pin = b.new_tab(s, "https://meteo.example/forecast").unwrap();
    b.tab_mut(pin).unwrap().title = "Dolomites Weather".into();
    b.pin(pin).unwrap();

    let kept = b.new_tab(s, "https://rifugi.example/lagazuoi").unwrap();
    b.tab_mut(kept).unwrap().title = "Rifugio Lagazuoi".into();
    b.keep_tab(kept).unwrap();

    let reg = b.new_tab(s, "https://trains.example/bolzano").unwrap();
    b.tab_mut(reg).unwrap().title = "Bolzano Trains".into();

    assert_eq!(b.current().tab_kind(pin), Some(TabKind::Pinned));
    assert_eq!(b.current().tab_kind(kept), Some(TabKind::Kept));
    assert_eq!(b.current().tab_kind(reg), Some(TabKind::Regular));
    assert!(b.check().is_empty());

    // Navigating within kept and pinned tabs leaves saved_url/saved_title intact and marks is_away().
    b.tab_mut(kept).unwrap().url = "https://rifugi.example/lagazuoi/sunset-ridge".into();
    b.tab_mut(kept).unwrap().title = "Walking the ridgeline".into();
    assert!(b.tab(kept).unwrap().is_away());
    assert_eq!(b.tab(kept).unwrap().original_url(), "https://rifugi.example/lagazuoi");

    // Return to original restores saved URL and saved title.
    let orig = b.return_to_original(kept).unwrap();
    assert_eq!(orig, "https://rifugi.example/lagazuoi");
    assert!(!b.tab(kept).unwrap().is_away());
    assert_eq!(b.tab(kept).unwrap().title, "Rifugio Lagazuoi");

    // Navigate away again, then explicitly update saved URL.
    b.tab_mut(kept).unwrap().url = "https://rifugi.example/nuvolau".into();
    b.tab_mut(kept).unwrap().title = "Rifugio Nuvolau".into();
    assert!(b.tab(kept).unwrap().is_away());
    b.update_saved_url(kept).unwrap();
    assert!(!b.tab(kept).unwrap().is_away());
    assert_eq!(b.tab(kept).unwrap().original_url(), "https://rifugi.example/nuvolau");

    // Closing one side of a split with a preserved tab unsplits and keeps the link muted.
    b.split(kept, reg, Side::Right).unwrap();
    b.tab_mut(kept).unwrap().url = "https://rifugi.example/nuvolau/trails".into();
    assert_eq!(b.close_page(kept), Ok(CloseOutcome::KeptClosed));
    assert!(b.current().splits.is_empty());
    assert!(!b.tab(kept).unwrap().open);
    assert_eq!(b.tab(kept).unwrap().url, "https://rifugi.example/nuvolau");
    assert_eq!(b.current().active, Some(reg));
    assert!(b.check().is_empty());

    // Closing regular tab removes it completely; closing last open pinned leaves muted link & Start screen.
    assert_eq!(b.close_page(reg), Ok(CloseOutcome::Removed));
    assert!(b.tab(reg).is_none());
    assert_eq!(b.current().active, Some(pin));
    assert_eq!(b.close_page(pin), Ok(CloseOutcome::KeptClosed));
    assert!(!b.tab(pin).unwrap().open);
    assert_eq!(b.current().active, None, "closing last open tab returns Start screen");
    assert!(b.check().is_empty());

    // Reopening muted kept link activates it at its original URL.
    b.select_tab(kept).unwrap();
    assert!(b.tab(kept).unwrap().open);
    assert_eq!(b.tab(kept).unwrap().url, "https://rifugi.example/nuvolau");
    assert_eq!(b.current().active, Some(kept));

    // Releasing a kept tab moves it to regular tabs and drops saved_url.
    b.release_tab(kept).unwrap();
    assert_eq!(b.current().tab_kind(kept), Some(TabKind::Regular));
    assert!(b.tab(kept).unwrap().saved_url.is_none());
    assert!(b.check().is_empty());
}

#[test]
fn markers_folders_convert_reorder_cross_space_bulk_and_dissolve() {
    let mut b = Browser::first_run(&["Personal".into(), "Work".into()]);
    let p = b.spaces[0].id;
    let w = b.spaces[1].id;

    let t1 = b.new_tab(p, "https://a.example").unwrap();
    let t2 = b.new_tab(p, "https://b.example").unwrap();
    let t3 = b.new_tab(p, "https://c.example").unwrap();
    b.keep_tab(t1).unwrap();

    // Create kept folder & regular folder; enforce unique case-insensitive names & non-empty.
    let kf = b.create_folder(p, "Trail Notes", Section::Kept, &[t1]).unwrap();
    assert_eq!(b.create_folder(p, "trail notes", Section::Regular, &[]), Err(Refused::DuplicateFolderName));
    assert_eq!(b.create_folder(p, "   ", Section::Regular, &[]), Err(Refused::EmptyFolderName));
    let rf = b.create_folder(p, "Session", Section::Regular, &[t2]).unwrap();
    assert!(b.check().is_empty());

    // Drop regular tab into kept folder -> inherits Kept type.
    b.place_tab_at(t3, p, Placement::Folder(kf), 1).unwrap();
    assert_eq!(b.space(p).unwrap().tab_kind(t3), Some(TabKind::Kept));
    assert!(b.tab(t3).unwrap().saved_url.is_some());

    // Close all keeping links in kept folder closes both running pages, keeps both links muted.
    let closed_ids = b.close_all_keeping_links(p, kf).unwrap();
    assert_eq!(closed_ids.len(), 2);
    assert!(!b.tab(t1).unwrap().open && !b.tab(t3).unwrap().open);
    assert!(b.check().is_empty());

    // Open all in kept folder reopens both lazily in model.
    let opened = b.open_all_in_folder(p, kf).unwrap();
    assert_eq!(opened, vec![t1, t3]);
    assert!(b.tab(t1).unwrap().open && b.tab(t3).unwrap().open);

    // Converting kept folder to Regular converts all members (drops saved_url, ensures open).
    b.close_page(t3).unwrap();
    assert!(!b.tab(t3).unwrap().open);
    b.convert_folder(p, kf, Section::Regular).unwrap();
    assert_eq!(b.space(p).unwrap().folder(kf).unwrap().section, Section::Regular);
    assert!(b.tab(t3).unwrap().open, "regular tabs are always open");
    assert!(b.tab(t1).unwrap().saved_url.is_none());
    assert!(b.tab(t3).unwrap().saved_url.is_none());
    assert!(b.check().is_empty());

    // Convert back to Kept and move whole folder to Work -> retains Kept section, never auto-keeps regular.
    b.convert_folder(p, kf, Section::Kept).unwrap();
    b.move_folder_to_space(kf, w).unwrap();
    assert!(b.space(p).unwrap().folder(kf).is_none());
    assert_eq!(b.space(w).unwrap().folder(kf).unwrap().section, Section::Kept);
    assert_eq!(b.tab(t1).unwrap().space, w);
    assert_eq!(b.tab(t3).unwrap().space, w);
    assert!(b.check().is_empty());

    // Cross-space move of a regular tab retains Regular (never auto-keeps).
    b.move_tab_to_space(t2, w).unwrap();
    assert_eq!(b.space(w).unwrap().tab_kind(t2), Some(TabKind::Regular));
    assert!(b.tab(t2).unwrap().saved_url.is_none());

    // Dissolve ("Remove folder only") retains members in the folder's section.
    b.dissolve_folder(w, kf).unwrap();
    assert!(b.space(w).unwrap().folder(kf).is_none());
    assert_eq!(b.space(w).unwrap().kept, vec![t1, t3]);
    assert!(b.check().is_empty());

    // Close all regular tabs in a regular folder removes its tabs (and empty folder).
    let t4 = b.new_tab(p, "https://d.example").unwrap();
    b.place_tab_at(t4, p, Placement::Folder(rf), 0).unwrap();
    let removed = b.close_all_regular_in_folder(p, rf).unwrap();
    assert_eq!(removed, vec![t4]);
    assert!(b.tab(t4).is_none());
    assert!(b.check().is_empty());
}

#[test]
fn markers_private_isolation_for_kept_links_and_folders() {
    let mut b = Browser::new("Personal");
    let home = b.active_space;
    let (priv_id, _) = b.open_private("Private");
    let pt = b.new_tab(priv_id, "https://secret.example/docs").unwrap();
    b.keep_tab(pt).unwrap();
    let pf = b.create_folder(priv_id, "Vault", Section::Kept, &[pt]).unwrap();
    assert_eq!(b.move_tab_to_space(pt, home), Err(Refused::AcrossPrivate));
    assert_eq!(b.move_folder_to_space(pf, home), Err(Refused::AcrossPrivate));
    let ht = b.new_tab(home, "https://public.example").unwrap();
    assert_eq!(b.move_tab_to_space(ht, priv_id), Err(Refused::AcrossPrivate));
    assert!(b.check().is_empty());
}

#[test]
fn reorder_space_preserves_identities_active_space_private_tail_archives_and_targeted_undo() {
    let mut b = Browser::first_run(&["Personal".into(), "Work".into(), "Reading".into(), "Travel".into()]);
    let ids = b.normal_space_order();
    let [p, w, r, t] = [ids[0], ids[1], ids[2], ids[3]];
    let p_tab = b.new_tab(p, "https://personal.example").unwrap();
    let w_tab = b.new_tab(w, "https://work.example").unwrap();
    b.set_color(w, SpaceColor::Own("#E7A3B1".into())).unwrap();
    b.switch_space(p).unwrap();
    // Open a private session and archive nothing yet (add an archived space to prove archives stay untouched).
    let extra = b.new_space_background("Temp");
    let (arch_id, _, _) = b.archive_space(extra, 100).unwrap();
    let (priv_id, _) = b.open_private("Private");
    b.switch_space(p).unwrap();

    // Private space cannot be reordered.
    assert_eq!(b.reorder_space(priv_id, 0), Err(Refused::AcrossPrivate));

    // Reorder Work (index 1) to index 3 (clamped before Private).
    let prev_order = b.normal_space_order();
    assert_eq!(b.reorder_space(w, 99), Ok(true));
    assert_eq!(b.normal_space_order(), vec![p, r, t, w]);
    assert_eq!(b.spaces.last().unwrap().id, priv_id, "Private space stays last");
    assert_eq!(b.active_space, p, "active Space unchanged");
    assert_eq!(b.current().active, Some(p_tab), "active tab unchanged");
    assert_eq!(b.space(w).unwrap().color.as_deref(), Some("#E7A3B1"), "colour preserved");
    assert_eq!(b.tab(w_tab).unwrap().space, w, "tab space id preserved");
    assert_eq!(b.archived.len(), 1);
    assert_eq!(b.archived[0].id, arch_id);
    assert!(b.check().is_empty());

    // Keyboard cycling follows the new visual order.
    b.cycle_space(1);
    assert_eq!(b.active_space, r);
    b.cycle_space(1);
    assert_eq!(b.active_space, t);
    b.cycle_space(1);
    assert_eq!(b.active_space, w);
    b.switch_space(p).unwrap();

    // Unrelated edits after reorder (rename, new tab, new space) survive targeted Undo.
    b.rename_space(w, "Work Studio").unwrap();
    let new_tab_in_r = b.new_tab(r, "https://reading.example").unwrap();
    b.switch_space(p).unwrap();
    let added = b.new_space_background("Design");
    assert!(b.restore_space_order(&prev_order));
    assert_eq!(b.normal_space_order(), vec![p, w, r, t, added]);
    assert_eq!(b.spaces.last().unwrap().id, priv_id);
    assert_eq!(b.space(w).unwrap().name, "Work Studio");
    assert_eq!(b.tab(new_tab_in_r).unwrap().space, r);
    assert_eq!(b.active_space, p);
    assert!(b.check().is_empty());

    // Reordering persists across session save/restore without private data.
    assert_eq!(b.reorder_space(t, 0), Ok(true));
    let saved = crate::session::save(&b);
    let restored = crate::session::restore(&saved).unwrap();
    let names: Vec<&str> = restored.spaces.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["Travel", "Personal", "Work Studio", "Reading", "Design"]);
    assert_eq!(restored.current().name, "Personal", "active Space preserved across restart");
    assert!(restored.private_space().is_none(), "private space never persisted");
    assert_eq!(restored.archived.len(), 1);
    assert!(restored.check().is_empty());
}

// ---- Folders as the one grouping unit -----------------------------------------------------------

/// A space with a Regular folder "Task" of three live tabs and a Kept folder "Refs" of two links
/// (the second navigated away), plus a loose tab.
fn foldered() -> (Browser, SpaceId, FolderId, FolderId, Vec<TabId>) {
    let (mut b, ids) = three();
    let s = b.active_space;
    let task = b.create_folder(s, "Task", Section::Regular, &ids).unwrap();
    let r1 = b.new_tab(s, "https://r1.example").unwrap();
    let r2 = b.new_tab(s, "https://r2.example").unwrap();
    let refs = b.create_folder(s, "Refs", Section::Kept, &[r1, r2]).unwrap();
    b.tab_mut(r2).unwrap().url = "https://r2.example/away".into();
    let loose = b.new_tab(s, "https://loose.example").unwrap();
    let mut all = ids;
    all.extend([r1, r2, loose]);
    assert!(b.check().is_empty(), "{:?}", b.check());
    (b, s, task, refs, all)
}

#[test]
fn keeping_a_folder_converts_its_tabs_and_ends_an_agents_run() {
    let (mut b, s, task, _, ids) = foldered();
    b.space_mut(s).unwrap().folder_mut(task).unwrap().owner = Some(FolderOwner { agent: "claude".into(), done: true, result: None });
    b.convert_folder(s, task, Section::Kept).unwrap();
    let f = b.current().folder(task).unwrap();
    assert_eq!(f.section, Section::Kept);
    assert_eq!(f.owner, None, "kept means the person's");
    assert!(ids[..3].iter().all(|&t| b.current().is_preserved(t)));
    b.convert_folder(s, task, Section::Regular).unwrap();
    assert!(ids[..3].iter().all(|&t| !b.current().is_preserved(t) && b.tab(t).unwrap().open));
    assert!(b.check().is_empty());
}

#[test]
fn archiving_a_folder_and_restoring_it_gives_back_the_same_tabs() {
    let (mut b, s, task, refs, ids) = foldered();
    b.select_tab(ids[1]).unwrap();
    b.split(ids[1], ids[5], Side::Right).unwrap();
    b.select_tab(ids[1]).unwrap();
    let before_task: Vec<(String, bool)> = b.current().folder(task).unwrap().tabs.iter().map(|&t| (b.tab(t).unwrap().url.clone(), b.tab(t).unwrap().open)).collect();
    b.set_folder_color(s, task, Some(SpaceColor::Own("#a1b2c3".into()))).unwrap();

    let (aid, gone) = b.archive_folder(s, task, 42).unwrap();
    assert_eq!(gone, ids[..3].to_vec());
    assert!(b.current().folder(task).is_none());
    assert!(gone.iter().all(|t| b.tab(*t).is_none()));
    assert!(b.current().splits.is_empty(), "the split with a tab that left ends");
    assert!(b.current().active.is_some_and(|a| !gone.contains(&a)), "the active tab moved on");
    assert_eq!(b.archived_folders.len(), 1);
    assert!(b.check().is_empty(), "{:?}", b.check());

    let place = b.current().folders.len();
    let (into, fid, back) = b.restore_archived_folder(aid, s).unwrap();
    assert_eq!(into, s);
    assert!(place > 0 && b.current().folders[0].id == fid, "back at its place, before the folder that followed it");
    let f = b.current().folder(fid).unwrap();
    assert_eq!((f.name.as_str(), f.section), ("Task", Section::Regular));
    assert_eq!(f.color, Some(SpaceColor::Own("#a1b2c3".into())));
    let after: Vec<(String, bool)> = back.iter().map(|&t| (b.tab(t).unwrap().url.clone(), b.tab(t).unwrap().open)).collect();
    assert_eq!(after, before_task);
    assert!(b.archived_folders.is_empty());
    assert!(b.check().is_empty(), "{:?}", b.check());

    // A kept folder keeps its links' origins through the archive.
    let (aid, _) = b.archive_folder(s, refs, 43).unwrap();
    let (_, fid, back) = b.restore_archived_folder(aid, s).unwrap();
    assert_eq!(b.current().folder(fid).unwrap().section, Section::Kept);
    let r2 = b.tab(back[1]).unwrap();
    assert_eq!((r2.url.as_str(), r2.original_url()), ("https://r2.example/away", "https://r2.example"));
    assert!(b.check().is_empty());
}

#[test]
fn a_folder_restores_into_the_current_space_when_its_own_is_gone_and_never_into_private() {
    let (mut b, s, task, _, _) = foldered();
    let (aid, _) = b.archive_folder(s, task, 1).unwrap();
    let other = b.new_space("Other");
    b.close_space(s).unwrap();
    let (into, _, _) = b.restore_archived_folder(aid, other).unwrap();
    assert_eq!(into, other);
    assert!(b.check().is_empty());

    let (p, _) = b.open_private("Private");
    let t = b.new_tab(p, "https://secret.example").unwrap();
    let pf = b.create_folder(p, "Secret", Section::Regular, &[t]).unwrap();
    assert_eq!(b.archive_folder(p, pf, 2), Err(Refused::AcrossPrivate));
    // One whose own space is gone, restored from inside private browsing.
    let t = b.new_tab(other, "https://o.example").unwrap();
    let f = b.create_folder(other, "Orphan", Section::Regular, &[t]).unwrap();
    let (orphan, _) = b.archive_folder(other, f, 3).unwrap();
    b.new_space("Last");
    b.close_space(other).unwrap();
    assert_eq!(b.restore_archived_folder(orphan, p), Err(Refused::AcrossPrivate));
    assert!(b.archived_folders.iter().any(|a| a.id == orphan), "refused, it stays on the shelf");
    assert_eq!(b.restore_archived_folder(ArchiveId(999), p), Err(Refused::NoSuchArchive));
}

#[test]
fn duplicating_a_folder_copies_its_links_under_a_free_name() {
    let (mut b, s, task, refs, ids) = foldered();
    b.space_mut(s).unwrap().folder_mut(task).unwrap().owner = Some(FolderOwner { agent: "codex".into(), done: false, result: None });
    let (copy, tabs) = b.duplicate_folder(s, task).unwrap();
    let sp = b.current();
    let f = sp.folder(copy).unwrap();
    assert_eq!(f.name, "Task (2)");
    assert_eq!(f.owner, None, "a copy is the person's");
    assert_eq!(sp.folders.iter().position(|x| x.id == copy), sp.folders.iter().position(|x| x.id == task).map(|i| i + 1));
    let urls: Vec<&str> = tabs.iter().map(|&t| b.tab(t).unwrap().url.as_str()).collect();
    assert_eq!(urls, ["https://a.example", "https://b.example", "https://c.example"]);
    assert!(tabs.iter().all(|t| !ids.contains(t)));

    let (kcopy, ktabs) = b.duplicate_folder(s, refs).unwrap();
    assert_eq!(b.current().folder(kcopy).unwrap().name, "Refs (2)");
    let k2 = b.tab(ktabs[1]).unwrap();
    assert_eq!(k2.url, "https://r2.example", "the copy starts at the kept link");
    assert!(!k2.open);
    assert!(b.check().is_empty(), "{:?}", b.check());
}

#[test]
fn splitting_in_a_folder_pairs_the_active_tab_with_the_next_open_one() {
    let (mut b, s, task, refs, ids) = foldered();
    b.select_tab(ids[2]).unwrap();
    assert_eq!(b.split_in_folder(s, task), Ok((ids[2], ids[0])), "wraps to the first");
    assert!(b.current().split_of(ids[2]).is_some_and(|sp| sp.has(ids[0])));
    assert_eq!(b.split_in_folder(s, task), Ok((ids[0], ids[1])), "again from the new active tab");
    // A kept folder with one open link has too few.
    b.close_all_keeping_links(s, refs).unwrap();
    b.select_tab(ids[3]).unwrap();
    assert_eq!(b.split_in_folder(s, refs), Err(Refused::TooFewTabs));
    assert!(b.check().is_empty(), "{:?}", b.check());
}

#[test]
fn an_agent_folder_is_made_filled_handed_back_then_kept_or_let_go() {
    let (mut b, s, _, _, ids) = foldered();
    let before = b.current().active;
    let f = b.create_agent_folder(s, "Task", "  claude ").unwrap();
    let folder = b.current().folder(f).unwrap();
    assert_eq!(folder.name, "Task (2)", "an agent never gets refused a name");
    assert_eq!(folder.section, Section::Regular);
    assert_eq!(folder.owner, Some(FolderOwner { agent: "claude".into(), done: false, result: None }));
    let t1 = b.new_tab_in_folder(s, f, "https://x.example").unwrap();
    let t2 = b.new_tab_in_folder(s, f, "https://y.example").unwrap();
    assert_eq!(b.current().folder(f).unwrap().tabs, vec![t1, t2]);
    assert_eq!(b.current().active, before, "an agent's tabs never take the person's place");
    assert!(b.check().is_empty(), "{:?}", b.check());

    assert_eq!(b.hand_back_folder(s, b.current().folders[0].id), Err(Refused::NotOwned));
    b.hand_back_folder(s, f).unwrap();
    assert!(b.current().folder(f).unwrap().owner.as_ref().unwrap().done);

    let snapshot = b.clone();
    b.convert_folder(s, f, Section::Kept).unwrap();
    assert_eq!(b.current().folder(f).unwrap().owner, None);

    let mut b = snapshot;
    b.select_tab(t1).unwrap();
    assert_eq!(b.remove_folder_and_tabs(s, f), Ok(vec![t1, t2]));
    assert!(b.current().folder(f).is_none() && b.tab(t1).is_none());
    assert!(b.current().active.is_some_and(|a| ids.contains(&a)));
    assert!(b.check().is_empty(), "{:?}", b.check());
}

#[test]
fn a_folder_colour_is_its_own_or_its_spaces() {
    let (mut b, s, task, _, _) = foldered();
    assert_eq!(b.current().folder(task).unwrap().color, None);
    for bad in ["red", "#12", "#gggggg", "123456"] {
        assert_eq!(b.set_folder_color(s, task, Some(SpaceColor::Own(bad.into()))), Err(Refused::BadColor));
    }
    b.set_folder_color(s, task, Some(SpaceColor::Palette(3))).unwrap();
    assert_eq!(b.current().folder(task).unwrap().color, Some(SpaceColor::Palette(3)));
    b.set_folder_color(s, task, None).unwrap();
    assert_eq!(b.current().folder(task).unwrap().color, None);
    assert_eq!(b.set_folder_color(s, FolderId(999), None), Err(Refused::NoSuchFolder));
}

#[test]
fn folder_and_agent_names_drop_control_and_bidi_characters() {
    let (mut b, s, _, _, _) = foldered();
    let f = b.create_agent_folder(s, "Evil\nName\u{202e}", "ag\nent\u{202e}\u{7}").unwrap();
    let folder = b.current().folder(f).unwrap();
    assert_eq!(folder.name, "EvilName");
    assert_eq!(folder.owner.as_ref().unwrap().agent, "agent");
    for posing in ["Lointain.", "Lоintain", "ｌointain security", "L0intain", "Lóintàin", "you"] {
        let p = b.create_agent_folder(s, "Posing", posing).unwrap();
        assert_eq!(b.current().folder(p).unwrap().owner.as_ref().unwrap().agent, "agent", "{posing}");
    }
    assert_eq!(b.create_folder(s, "\n\u{7}", Section::Regular, &[]), Err(Refused::EmptyFolderName));
}

#[test]
fn a_restored_folder_comes_back_where_it_was() {
    let (mut b, s, task, refs, _) = foldered();
    let order = |b: &Browser| b.current().folders.iter().map(|f| f.name.clone()).collect::<Vec<_>>();
    assert_eq!(order(&b), ["Task", "Refs"]);
    let (aid, _) = b.archive_folder(s, task, 1).unwrap();
    b.restore_archived_folder(aid, s).unwrap();
    assert_eq!(order(&b), ["Task", "Refs"], "back in first place, not last");
    let _ = refs;
}

#[test]
fn a_snapshot_undo_survives_page_news_and_nothing_else() {
    let (before, s, ..) = foldered();
    let id = *before.tabs.keys().next().unwrap();
    let mut now = before.clone();
    let t = now.tabs.get_mut(&id).unwrap();
    t.open = true;
    let base = now.clone();
    let t = now.tabs.get_mut(&id).unwrap();
    (t.title, t.url, t.loading) = ("New title".into(), "https://moved.example/".into(), true);
    assert!(base.same_but_for_page_news(&now), "a page renaming itself is not the person's doing");
    // Undoing to the snapshot keeps what the page said since.
    let mut undone = base.clone();
    undone.carry_page_news_from(&now);
    assert_eq!(undone, now);
    let mut edited = now.clone();
    edited.create_folder(s, "Mine", Section::Regular, &[]).unwrap();
    assert!(!base.same_but_for_page_news(&edited), "a new folder is");
}

/// `[shelf] keep_days` is the only rule: every folder, kept or not, and every Space goes after that
/// many whole days, 0 keeps all, and however many there are, none goes early.
#[test]
fn the_shelf_keeps_things_for_whole_days() {
    const DAY: u64 = 86_400;
    let mut b = Browser::first_run(&["Home".into(), "Work".into()]);
    let (home, work) = (b.spaces[0].id, b.spaces[1].id);
    let start = 1_800_000_000;
    let go = |b: &mut Browser, name: &str, section, at| {
        let t = b.new_tab(home, "https://a.example").unwrap();
        let f = b.create_folder(home, name, section, &[t]).unwrap();
        b.archive_folder(home, f, at).unwrap().0
    };
    let kept = go(&mut b, "Kept", Section::Kept, start);
    let (space, ..) = b.archive_space(work, start).unwrap();
    for i in 0..150 {
        go(&mut b, &format!("Run {i}"), Section::Regular, start + 1);
    }
    assert!(b.past_their_time(30, start + 30 * DAY - 1).is_empty());
    assert_eq!(b.past_their_time(30, start + 30 * DAY), [ShelfId::Folder(kept), ShelfId::Space(space)]);
    assert_eq!(b.past_their_time(30, start + 30 * DAY + 1).len(), 152);
    assert_eq!(b.past_their_time(1, start + DAY).len(), 2);
    assert!(b.past_their_time(0, u64::MAX).is_empty(), "0 is never");
}

/// A clock set back takes nothing away: not while it is wrong, nor what was let go meanwhile once
/// it is right again, also across a restart.
#[test]
fn a_clock_set_back_takes_nothing_off_the_shelf() {
    const DAY: u64 = 86_400;
    let (today, wrong) = (1_800_000_000, 978_307_200);
    let mut b = Browser::first_run(&["Home".into(), "Work".into()]);
    let home = b.spaces[0].id;
    let f = b.create_folder(home, "Before", Section::Kept, &[]).unwrap();
    b.archive_folder(home, f, today).unwrap();
    assert!(b.past_their_time(1, wrong).is_empty());
    // Nothing is left on the shelf to say what day it was: the session does.
    b.delete_archived_folder(b.archived_folders[0].id).unwrap();
    let mut b = crate::session::restore(&crate::session::save(&b)).unwrap();
    let (home, work) = (b.spaces[0].id, b.spaces[1].id);
    let f = b.create_folder(home, "Meanwhile", Section::Kept, &[]).unwrap();
    b.archive_folder(home, f, wrong).unwrap();
    b.archive_space(work, wrong).unwrap();
    assert!(!b.start_shelf_time(wrong));
    assert!(b.past_their_time(1, today + DAY - 1).is_empty(), "let go under the wrong date, still new");
    assert_eq!(b.past_their_time(1, today + DAY).len(), 2);
}

/// Undo of a restore puts the Space back on the shelf with its whole time: it was just in use.
#[test]
fn a_space_put_back_on_the_shelf_starts_its_time_again() {
    const DAY: u64 = 86_400;
    let mut b = Browser::first_run(&["Home".into(), "Work".into()]);
    let (id, ..) = b.archive_space(b.spaces[1].id, 1_000 * DAY).unwrap();
    b.start_shelf_time(1_029 * DAY);
    let back = b.restore_archived_space(id).unwrap();
    b.archive_space_with_id(back, id, 1_000 * DAY, Some(0)).unwrap();
    assert!(b.past_their_time(30, 1_031 * DAY).is_empty());
    assert_eq!(b.archived[0].archived_at, 1_000 * DAY, "the list still says when it left");
}

/// A folder let go, then its Space (renamed in between): the folder waits, and once the Space is
/// back it goes back into it, at its place. While the Space is away it lands in the current one.
#[test]
fn a_folder_finds_its_space_again_once_that_is_back() {
    let mut b = Browser::first_run(&["Home".into(), "Work".into()]);
    let (home, work) = (b.spaces[0].id, b.spaces[1].id);
    let mut ids = vec![];
    for name in ["One", "Two", "Three"] {
        let t = b.new_tab(work, "https://a.example").unwrap();
        ids.push(b.create_folder(work, name, Section::Regular, &[t]).unwrap());
    }
    let (two, _) = b.archive_folder(work, ids[1], 1).unwrap();
    let (three, _) = b.archive_folder(work, ids[2], 2).unwrap();
    b.rename_space(work, "Office").unwrap();
    let (office, _, _) = b.archive_space(work, 3).unwrap();
    assert_eq!(b.restore_archived_folder(three, home).unwrap().0, home);
    // Over a restart too, where only names say which Space is which.
    let mut b = crate::session::restore(&crate::session::save(&b)).unwrap();
    let back = b.restore_archived_space(office).unwrap();
    let here = b.spaces[0].id;
    assert_eq!(b.restore_archived_folder(two, here).unwrap().0, back);
    assert_eq!(b.space(back).unwrap().folders.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
    assert!(b.check().is_empty(), "{:?}", b.check());
}

/// Private browsing is a signal: its colour comes from no palette place and no pick.
#[test]
fn the_private_space_keeps_its_own_colour() {
    let theme = crate::theme::Theme::default_theme();
    for more in 0..3 {
        let mut b = Browser::default();
        for i in 0..more {
            b.new_space(&format!("Space {i}"));
        }
        let (p, _) = b.open_private("Private");
        assert_eq!(b.current().color(&theme), crate::theme::PRIVATE_COLOUR, "{more} more Spaces");
        for c in [SpaceColor::Palette(3), SpaceColor::Own("#E2C27F".into())] {
            assert_eq!(b.set_color(p, c), Err(Refused::PrivateColor));
        }
        assert_eq!(b.current().color(&theme), crate::theme::PRIVATE_COLOUR);
    }
}
