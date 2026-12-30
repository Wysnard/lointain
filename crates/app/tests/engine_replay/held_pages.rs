use super::*;
use lointain::drag::UndoKind;
use lointain_core::{Section, SpaceId};
use lointain_engine::HELD_BASE;

// ---- closed pages kept for what was typed in them (`held.rs`) ---------------------------------------------------

const FORM: &str = "127.0.0.1:47183/form.html";

/// The app with Chromium ready and nothing recorded: each test answers for its pages.
fn live() -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (mut rt, replay) = app(vec![Step::Got(Event::Ready)]);
    settle(&mut rt);
    (rt, replay)
}

fn open(rt: &mut Runtime<State>, url: &str) -> TabId {
    let id = rt.state.open_new_tab(url).unwrap();
    settle(rt);
    id
}

/// What the app sends while `step` runs, and in the frames after it.
fn sent_by(rt: &mut Runtime<State>, replay: &RefCell<Replay>, step: impl FnOnce(&mut Runtime<State>)) -> Vec<Command> {
    let from = replay.borrow().sent.len();
    step(rt);
    settle(rt);
    replay.borrow().sent[from..].to_vec()
}

/// The `n`th kept page answers.
fn answer(rt: &mut Runtime<State>, replay: &RefCell<Replay>, n: u64, why: &str) {
    for s in busy_with(n, why) {
        let Step::Got(e) = s else { unreachable!() };
        replay.borrow_mut().deliver(e);
    }
    settle(rt);
}

fn close_selected(rt: &mut Runtime<State>, tabs: &[TabId]) {
    rt.state.tab_selection.space = Some(rt.state.b.active_space);
    rt.state.tab_selection.tabs.extend(tabs);
    rt.state.close_selected_tabs();
}

fn back(n: u64, tab: TabId) -> Command {
    Command::PromoteTab { from: HELD_BASE + n, to: tab.0 }
}

fn undo(rt: &mut Runtime<State>) {
    assert_eq!(rt.state.visible_toast().and_then(|t| t.action.clone()), Some(lointain_core::toast::ToastAction::Undo), "Undo is on offer");
    assert!(rt.state.can_undo_move(), "and can run");
    rt.state.undo_move();
}

/// ⌘W on a page with a half-written reply, against real Chromium's answers (hold.jsonl): the tab
/// goes at once, with no dialog; Undo brings back the page itself, whose text is still there (it
/// says "typing" when a move asks). Closed again, it waits past the toast and goes when its own
/// time is up.
#[test]
fn undo_brings_back_the_page_with_its_text() {
    let (mut rt, replay) = app(trace("hold.jsonl"));
    open_from_bar(&mut rt, FORM);
    shortcut(&mut rt, &replay, "tab.close");
    assert!(rt.state.b.tab(TabId(3)).is_none() && rt.state.confirm.is_none(), "closed at once, no dialog");
    assert_eq!(rt.state.held.tabs(), vec![TabId(3)], "the page said it holds text: it waits");
    click_key(&mut rt, "toast-action");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    assert_eq!(rt.state.b.tab(TabId(3)).map(|t| (t.title.as_str(), t.loading)), Some(("form", false)), "as it was, nothing loads");
    assert!(rt.state.held.tabs().is_empty());

    let to_work = lointain::moves::commands(&rt.state).into_iter().find(|c| c.title == "Move tab to Work").unwrap().id;
    rt.update(move |s, _| assert!(lointain::moves::run(s, &to_work)));
    settle(&mut rt);
    assert!(matches!(rt.state.confirm, Some(lointain::confirm::SpaceConfirm::MoveBusy { .. })), "the text is still in the page");
    rt.click("confirm-cancel");
    settle(&mut rt);

    shortcut(&mut rt, &replay, "tab.close");
    assert_eq!(rt.state.held.tabs(), vec![TabId(3)]);
    for _ in 0..8 {
        rt.frame(1.0);
    }
    assert!(rt.state.visible_toast().is_none(), "Undo's time is up");
    assert_eq!(rt.state.held.tabs(), vec![TabId(3)], "and the page still waits");
    rt.frame(lointain::held::HELD_FOR);
    assert!(rt.state.held.tabs().is_empty(), "until its own time is up");
    played_to_the_end(&replay, "hold");
}

/// Only what the person would lose is kept: typed text, a "Leave site?" guard, a download. A page
/// that holds nothing, plays, or uses the camera goes as soon as it says so.
#[test]
fn only_a_page_holding_something_is_kept() {
    for (why, stays) in [("", false), ("playing", false), ("in a call", false), ("typing", true), ("guarded", true), ("downloading", true)] {
        let (mut rt, replay) = live();
        let t = open(&mut rt, "https://a.example/");
        let sent = sent_by(&mut rt, &replay, |rt| rt.state.close(t));
        assert_eq!(sent, [hold(t.0, 1)], "{why}: until it answers, it is kept");
        let sent = sent_by(&mut rt, &replay, |rt| answer(rt, &replay, 1, why));
        assert_eq!(sent.contains(&let_go(1)), !stays, "{why}");
        assert_eq!(!rt.state.held.tabs().is_empty(), stays, "{why}");
        // Undo reopens the tab either way: the page itself, or its address.
        let sent = sent_by(&mut rt, &replay, undo);
        assert_eq!(sent.contains(&back(1, t)), stays, "{why}: {sent:?}");
        assert_eq!(sent.iter().any(|c| matches!(c, Command::CreateTab { tab, .. } if *tab == t.0)), !stays, "{why}: {sent:?}");
        assert!(rt.state.created.contains(&t));
    }
}

/// The gap this closes: a page with typed text no longer goes with its toast. Whatever ends the
/// Undo (another notice, a dismissal, private browsing), ⇧⌘T still brings the page itself back.
#[test]
fn a_kept_page_outlives_its_toast() {
    let ends: [(&str, fn(&mut Runtime<State>)); 4] = [
        ("another notice", |rt| rt.state.notify("Copied")),
        ("dismissed", |rt| {
            rt.state.dismiss_toast();
        }),
        ("its time was up", |rt| {
            for _ in 0..8 {
                rt.frame(1.0);
            }
        }),
        ("private browsing came and went", |rt| {
            rt.state.open_private();
            settle(rt);
            rt.state.end_private();
        }),
    ];
    for (what, end) in ends {
        let (mut rt, replay) = live();
        let t = open(&mut rt, "https://a.example/");
        rt.state.close(t);
        answer(&mut rt, &replay, 1, "typing");
        let sent = sent_by(&mut rt, &replay, end);
        assert!(!sent.contains(&let_go(1)), "{what}: {sent:?}");
        assert!(!rt.state.can_undo_move() || !rt.state.toast.offers_undo(), "{what}: no Undo any more");
        assert_eq!(rt.state.held.tabs(), vec![t], "{what}");
        let sent = sent_by(&mut rt, &replay, |rt| rt.state.reopen());
        assert!(sent.contains(&back(1, rt.state.b.current().active.unwrap())), "{what}: {sent:?}");
    }
}

/// Two tabs closed one after the other: Undo brings the second back with its text, and ⇧⌘T the
/// first with its own. The same with ⇧⌘T alone, for two tabs at one address.
#[test]
fn closing_one_tab_after_another_loses_neither_page() {
    let (mut rt, replay) = live();
    let (a, b) = (open(&mut rt, "https://a.example/"), open(&mut rt, "https://b.example/"));
    rt.state.close(b);
    answer(&mut rt, &replay, 1, "typing");
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.close(a));
    assert_eq!(sent, [hold(a.0, 2)]);
    answer(&mut rt, &replay, 2, "typing");
    let sent = sent_by(&mut rt, &replay, undo);
    assert!(sent.contains(&back(2, a)), "{sent:?}");
    assert!(rt.state.b.tab(b).is_none());
    assert_eq!(rt.state.held.tabs(), vec![b], "the first still waits");
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.reopen());
    assert!(sent.contains(&back(1, rt.state.b.current().active.unwrap())), "{sent:?}");
    assert!(rt.state.held.tabs().is_empty() && rt.state.closed.is_empty());

    let (c, d) = (open(&mut rt, "https://same.example/"), open(&mut rt, "https://same.example/"));
    for (t, n, title) in [(c, 3, "Draft C"), (d, 4, "Draft D")] {
        deliver(&mut rt, &replay, Event::Title(t.0, title.into()));
        rt.state.close(t);
        answer(&mut rt, &replay, n, "typing");
    }
    for (n, title) in [(4, "Draft D"), (3, "Draft C")] {
        let sent = sent_by(&mut rt, &replay, |rt| rt.state.reopen());
        let again = rt.state.b.current().active.unwrap();
        assert!(sent.contains(&back(n, again)), "{title}: {sent:?}");
        assert_eq!(rt.state.b.tab(again).map(|t| t.title.as_str()), Some(title));
    }
}

/// At most HELD_MAX pages wait, the last ones closed, and those of an Undo still on offer never
/// count: closing many at once loses none while Undo can bring them all back. A page that has not
/// answered yet pushes none out.
#[test]
fn only_the_last_few_pages_wait_but_all_of_an_undo_on_offer_do() {
    use lointain::held::HELD_MAX;
    let (mut rt, replay) = live();
    let n = HELD_MAX + 3;
    let tabs: Vec<TabId> = (0..n).map(|i| open(&mut rt, &format!("https://{i}.example/"))).collect();
    close_selected(&mut rt, &tabs);
    for i in 1..=n {
        answer(&mut rt, &replay, i as u64, "typing");
    }
    assert_eq!(rt.state.held.tabs(), tabs, "Undo can bring all of them back");
    rt.state.dismiss_toast();
    settle(&mut rt);
    assert_eq!(rt.state.held.tabs(), tabs[3..], "then only the last few wait");
    assert_eq!(rt.state.closed.len(), n, "the others still reopen, at their address");

    // Empty pages closed after them, not answered yet, take nobody's place.
    let empty: Vec<TabId> = (0..3).map(|i| open(&mut rt, &format!("https://e{i}.example/"))).collect();
    close_selected(&mut rt, &empty);
    rt.state.dismiss_toast();
    settle(&mut rt);
    assert_eq!(rt.state.held.tabs().len(), HELD_MAX + 3);
    for i in 1..=3 {
        answer(&mut rt, &replay, (n + i) as u64, "");
    }
    assert_eq!(rt.state.held.tabs(), tabs[3..]);
}

/// Several selected tabs closed at once: Undo gives the one with text its page, and the others
/// load again only when shown.
#[test]
fn closing_selected_tabs_keeps_the_page_with_text() {
    let (mut rt, replay) = live();
    let tabs: Vec<TabId> = ["a", "b", "c"].iter().map(|h| open(&mut rt, &format!("https://{h}.example/"))).collect();
    close_selected(&mut rt, &tabs);
    for (n, why) in [(1, ""), (2, "typing"), (3, "playing")] {
        answer(&mut rt, &replay, n, why);
    }
    assert_eq!(rt.state.held.tabs(), vec![tabs[1]]);
    let sent = sent_by(&mut rt, &replay, undo);
    assert!(sent.contains(&back(2, tabs[1])), "{sent:?}");
    assert!(rt.state.created.contains(&tabs[1]) && !rt.state.created.contains(&tabs[0]));
    assert!(tabs.iter().all(|t| rt.state.b.tab(*t).is_some()));
}

/// Every way a folder's pages close, with news from another page in between (its load ending must
/// not take the folder's Undo away): the page with text comes back with the folder.
#[test]
fn a_folders_undo_brings_back_its_page_with_text() {
    for how in ["close, links kept", "close", "let go", "archive"] {
        let (mut rt, replay) = live();
        let sp = rt.state.b.active_space;
        let tabs: Vec<TabId> = ["a", "b"].iter().map(|h| open(&mut rt, &format!("https://{h}.example/"))).collect();
        let front = open(&mut rt, "https://front.example/");
        let section = if matches!(how, "close, links kept" | "archive") { Section::Kept } else { Section::Regular };
        let fid = rt.state.b.create_folder(sp, "Trip", section, &tabs).unwrap();
        match how {
            "let go" => rt.state.let_go_folder(fid),
            "archive" => rt.state.let_go_folder(fid),
            _ => rt.state.close_folder_tabs(fid),
        }
        answer(&mut rt, &replay, 1, "");
        answer(&mut rt, &replay, 2, "typing");
        deliver(&mut rt, &replay, Event::Title(front.0, "Loaded since".into()));
        deliver(&mut rt, &replay, Event::Loading { tab: front.0, loading: false, back: false, forward: false, secure: true });
        assert_eq!(rt.state.held.tabs(), vec![tabs[1]], "{how}");
        let sent = sent_by(&mut rt, &replay, undo);
        let f = rt.state.b.current().folders.iter().find(|f| f.name == "Trip").unwrap_or_else(|| panic!("{how}: the folder is back")).tabs.clone();
        assert!(sent.contains(&back(2, f[1])), "{how}: {sent:?}");
        assert_eq!(rt.state.b.tab(f[1]).map(|t| (t.url.as_str(), t.open)), Some(("https://b.example/", true)), "{how}");
        assert!(rt.state.created.contains(&f[1]) && !rt.state.created.contains(&f[0]), "{how}: the other loads when shown");
        assert_eq!(rt.state.b.tab(front).map(|t| (t.title.as_str(), t.loading)), Some(("Loaded since", false)), "{how}: Undo keeps the other page's news");
        assert!(rt.state.b.check().is_empty(), "{how}: {:?}", rt.state.b.check());
    }
}

/// Archiving a Space: Undo restores it under new ids, and the page with text finds its tab again,
/// in the Space's own cookie jar.
#[test]
fn an_archived_spaces_undo_brings_back_its_page_with_text() {
    let (mut rt, replay) = live();
    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    let jar = rt.state.b.space_jar(work);
    rt.state.switch_space(work);
    let (a, b) = (open(&mut rt, "https://a.example/"), open(&mut rt, "https://b.example/"));
    let kept = open(&mut rt, "https://kept.example/");
    rt.state.b.keep_tab(kept).unwrap(); // first in the Space's order, made last
    rt.state.b.select_tab(b).unwrap();
    rt.state.archive_space(work);
    for (n, why) in [(1, ""), (2, "typing"), (3, "")] {
        answer(&mut rt, &replay, n, why);
    }
    assert_eq!(rt.state.held.tabs(), vec![a]);
    let sent = sent_by(&mut rt, &replay, undo);
    let sp = rt.state.b.current();
    assert_eq!(sp.name, "Work");
    let again = sp.tabs[0];
    assert_ne!(again, a);
    assert!(sent.contains(&back(2, again)), "{sent:?}");
    assert_eq!(rt.state.b.tab(again).map(|t| t.url.as_str()), Some("https://a.example/"));
    assert_eq!(rt.state.page_jars.get(&again).copied(), Some(jar));
    assert!(jar.is_some_and(|j| j.0 != 0), "Work has a jar of its own");
}

/// A pinned or kept tab closes its page and keeps its row. Undo gives the row its page back, even
/// when the row was opened again meanwhile: that newer page steps aside, kept too if it holds
/// text, and ⇧⌘T swaps the two back.
#[test]
fn a_kept_tabs_undo_brings_back_its_page_with_text() {
    for (pinned, reopened) in [(false, false), (true, false), (false, true)] {
        let (mut rt, replay) = live();
        let t = open(&mut rt, "https://a.example/start");
        if pinned { rt.state.b.pin(t).unwrap() } else { rt.state.b.keep_tab(t).unwrap() }
        deliver(&mut rt, &replay, Event::Url(t.0, "https://a.example/draft".into()));
        rt.state.close(t);
        answer(&mut rt, &replay, 1, "typing");
        assert!(rt.state.b.tab(t).is_some_and(|t| !t.open), "the row stays, closed");
        if reopened {
            rt.state.select(t);
            settle(&mut rt);
            assert!(rt.state.created.contains(&t));
            assert_eq!(rt.state.b.tab(t).map(|t| t.url.as_str()), Some("https://a.example/start"), "the link opens where it was kept");
        }
        let sent = sent_by(&mut rt, &replay, undo);
        assert!(sent.contains(&back(1, t)), "{sent:?}");
        assert_eq!(sent.contains(&hold(t.0, 2)), reopened, "{sent:?}");
        assert_eq!(rt.state.b.tab(t).map(|t| (t.url.as_str(), t.open)), Some(("https://a.example/draft", true)));
        if reopened {
            answer(&mut rt, &replay, 2, "typing");
            let sent = sent_by(&mut rt, &replay, |rt| rt.state.reopen());
            assert!(sent.contains(&back(2, t)) && sent.contains(&hold(t.0, 3)), "{sent:?}");
            assert_eq!(rt.state.b.tab(t).map(|t| t.url.as_str()), Some("https://a.example/start"));
        }
        assert!(rt.state.b.check().is_empty());
    }
}

/// A kept tab's page outlives the toast too: ⇧⌘T opens the row with it. Once the page is gone
/// there is nothing to reopen (the link is still in the sidebar), and a link removed from its
/// Space comes back as a kept link.
#[test]
fn reopening_a_kept_tab_uses_its_row() {
    let (mut rt, replay) = live();
    let front = open(&mut rt, "https://front.example/");
    let t = open(&mut rt, "https://a.example/");
    rt.state.b.keep_tab(t).unwrap();
    for (n, why) in [(1, "typing"), (2, "")] {
        rt.state.close(t);
        answer(&mut rt, &replay, n, why);
        rt.state.notify("Copied");
        settle(&mut rt);
        let tabs = rt.state.b.tabs.len();
        let sent = sent_by(&mut rt, &replay, |rt| rt.state.reopen());
        assert_eq!(sent.contains(&back(n, t)), why == "typing", "{sent:?}");
        assert_eq!(rt.state.b.tabs.len(), tabs, "no second tab");
        assert_eq!(rt.state.b.current().active, Some(if why == "typing" { t } else { front }));
    }
    rt.state.remove_tab(t);
    rt.state.notify("Copied");
    settle(&mut rt);
    rt.state.reopen();
    let again = rt.state.b.current().active.unwrap();
    assert_eq!(rt.state.b.current().kept, vec![again]);
}

/// A folder's page with text comes back when the folder does, long after the Undo went: from the
/// archive, in its own place, whatever else closed since.
#[test]
fn a_restored_folder_or_space_gets_its_page_back() {
    let (mut rt, replay) = live();
    let sp = rt.state.b.active_space;
    let tabs: Vec<TabId> = ["a", "a", "b"].iter().map(|h| open(&mut rt, &format!("https://{h}.example/"))).collect();
    let other = open(&mut rt, "https://other.example/");
    let fid = rt.state.b.create_folder(sp, "Trip", Section::Kept, &tabs).unwrap();
    rt.state.let_go_folder(fid);
    for (n, why) in [(1, ""), (2, "typing"), (3, "")] {
        answer(&mut rt, &replay, n, why);
    }
    assert_eq!(rt.state.held.tabs(), vec![tabs[1]]);
    rt.state.close(other);
    answer(&mut rt, &replay, 4, "typing");
    let id = rt.state.b.archived_folders[0].id;
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.restore_archived_folder(id));
    let f = rt.state.b.current().folders[0].tabs.clone();
    assert!(sent.contains(&back(2, f[1])), "the second of two tabs at one address: {sent:?}");
    assert_eq!(rt.state.held.tabs(), vec![other], "the other page still waits for its own tab");

    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    rt.state.switch_space(work);
    let (x, y) = (open(&mut rt, "https://x.example/"), open(&mut rt, "https://y.example/"));
    rt.state.close(y);
    answer(&mut rt, &replay, 5, "typing");
    rt.state.archive_space(work);
    answer(&mut rt, &replay, 6, "typing");
    rt.state.notify("Copied");
    let sent = sent_by(&mut rt, &replay, settle);
    assert!(sent.is_empty(), "both wait with the Space, and so does the tab closed in it before: {sent:?}");
    let aid = rt.state.b.archived[0].id;
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.restore_archived_space(aid));
    let again = rt.state.b.current().tabs[0];
    assert_ne!(again, x);
    assert!(sent.contains(&back(6, again)) && !sent.iter().any(|c| matches!(c, Command::CreateTab { .. })), "its page, and no other is made: {sent:?}");
    // Undoing the restore keeps the text as well: it goes back to waiting.
    let sent = sent_by(&mut rt, &replay, undo);
    assert!(sent.contains(&hold(again.0, 7)), "{sent:?}");
    answer(&mut rt, &replay, 7, "typing");
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.restore_archived_space(aid));
    assert!(sent.contains(&back(7, rt.state.b.current().tabs[0])), "{sent:?}");
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.reopen());
    assert!(sent.contains(&back(5, rt.state.b.current().active.unwrap())), "{sent:?}");
    assert_eq!(rt.state.b.current().name, "Work", "and the tab closed in Work before opens in Work");

    // Deleting it for good does not wait.
    let work = rt.state.b.active_space;
    rt.state.archive_space(work);
    answer(&mut rt, &replay, 8, "typing");
    answer(&mut rt, &replay, 9, "typing");
    assert_eq!(rt.state.held.tabs().len(), 3);
    rt.state.delete_archived_space(aid);
    let aid = rt.state.b.archived.last().map(|a| a.id);
    if let Some(aid) = aid {
        rt.state.delete_archived_space(aid);
    }
    assert_eq!(rt.state.held.tabs(), vec![other]);
}

/// ⌘W then ⇧⌘T: the reopened tab takes the page itself, and Undo no longer offers a second copy.
/// From a bulk close it takes its own page and leaves the rest to Undo.
#[test]
fn reopening_a_tab_takes_its_kept_page() {
    let (mut rt, replay) = live();
    let a = open(&mut rt, "https://a.example/");
    rt.state.close(a);
    answer(&mut rt, &replay, 1, "typing");
    deliver(&mut rt, &replay, Event::Title(HELD_BASE + 1, "Draft (1)".into()));
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.reopen());
    let again = rt.state.b.current().active.unwrap();
    assert!(sent.contains(&back(1, again)) && !sent.iter().any(|c| matches!(c, Command::CreateTab { .. } | Command::CloseTab(_))), "{sent:?}");
    assert_eq!(rt.state.b.tab(again).map(|t| (t.title.as_str(), t.loading)), Some(("Draft (1)", true)), "with what the page said while it waited");
    assert!(rt.state.undo.is_none() && rt.state.visible_toast().is_none(), "nothing left to undo");

    let (b, c) = (open(&mut rt, "https://b.example/"), open(&mut rt, "https://c.example/"));
    close_selected(&mut rt, &[b, c]);
    answer(&mut rt, &replay, 2, "typing");
    answer(&mut rt, &replay, 3, "typing");
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.reopen());
    assert!(sent.contains(&back(3, rt.state.b.current().active.unwrap())), "the last one closed: {sent:?}");
    assert_eq!(rt.state.held.tabs(), vec![b]);
    let sent = sent_by(&mut rt, &replay, undo);
    assert!(sent.contains(&back(2, b)), "{sent:?}");
    assert!(rt.state.b.tab(c).is_none(), "not opened twice");
}

/// Private browsing: a closed private page waits like any other, and ending the session lets it go
/// before the session's jar. The last private page closing ends the session, so it never waits.
#[test]
fn nothing_kept_outlives_private_browsing() {
    let (mut rt, replay) = live();
    let normal = open(&mut rt, "https://normal.example/");
    rt.state.close(normal);
    answer(&mut rt, &replay, 1, "typing");
    rt.state.open_private();
    let (a, b) = (open(&mut rt, "https://a.example/"), open(&mut rt, "https://b.example/"));
    rt.state.close(b);
    answer(&mut rt, &replay, 2, "typing");
    let sent = sent_by(&mut rt, &replay, undo);
    assert!(sent.contains(&back(2, b)), "Undo works inside: {sent:?}");
    rt.state.close(b);
    answer(&mut rt, &replay, 3, "typing");
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.end_private());
    let at = |c: &Command| sent.iter().position(|s| s == c).unwrap_or_else(|| panic!("{c:?} in {sent:?}"));
    assert!(at(&let_go(3)) < at(&Command::EndPrivate) && at(&Command::CloseTab(a.0)) < at(&Command::EndPrivate));
    assert_eq!(rt.state.held.tabs(), vec![normal], "a normal Space's page is not the session's: it stays");
    assert!(rt.state.undo.is_none() && rt.state.closed.iter().all(|c| c.tab.id == normal));

    rt.state.open_private();
    let only = open(&mut rt, "https://a.example/");
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.close(only));
    assert!(sent.contains(&Command::CloseTab(only.0)) && sent.contains(&Command::EndPrivate), "{sent:?}");
    assert!(!sent.iter().any(|c| matches!(c, Command::HoldTab { .. })), "{sent:?}");
}

/// Deleting a Space, or resetting its logins, lets the pages kept from it go before its jar does.
#[test]
fn a_dropped_jar_lets_its_kept_pages_go_first() {
    for (space, how) in [("Work", "reset"), ("Personal", "reset"), ("Work", "delete")] {
        let (mut rt, replay) = live();
        let sid: SpaceId = rt.state.b.spaces.iter().find(|s| s.name == space).unwrap().id;
        let jar = rt.state.b.space_jar(sid).unwrap();
        rt.state.switch_space(sid);
        let (_, t) = (open(&mut rt, "https://a.example/"), open(&mut rt, "https://b.example/"));
        rt.state.close(t);
        answer(&mut rt, &replay, 1, "typing");
        let sent = sent_by(&mut rt, &replay, |rt| match how {
            "reset" => assert!(rt.state.clear_space_logins(sid)),
            _ => {
                rt.state.confirm = Some(lointain::confirm::SpaceConfirm::DeleteSpace { space: sid, return_focus: None });
                settle(rt);
                rt.click("confirm-primary");
            }
        });
        let at = |c: &Command| sent.iter().position(|s| s == c).unwrap_or_else(|| panic!("{space} {how}: {c:?} in {sent:?}"));
        assert!(at(&let_go(1)) < at(&Command::DropJar(jar.0)), "{space} {how}: {sent:?}");
    }
}

/// A kept page is no tab: what it reports redraws nothing and opens nothing, and one that crashes
/// or closes itself goes. A page that failed to load holds nothing and never waits.
#[test]
fn a_kept_page_touches_nothing_on_screen() {
    for end in [Event::Crashed(HELD_BASE + 1), Event::Closed(HELD_BASE + 1)] {
        let (mut rt, replay) = live();
        let (a, b) = (open(&mut rt, "https://a.example/"), open(&mut rt, "https://b.example/"));
        rt.state.close(b);
        answer(&mut rt, &replay, 1, "typing");
        let tabs = rt.state.b.tabs.clone();
        for e in [
            Event::Url(HELD_BASE + 1, "https://b.example/2".into()),
            Event::PageFocused(HELD_BASE + 1),
            Event::OpenTab { from: HELD_BASE + 1, url: "https://ad.example/".into(), foreground: true, private: false },
        ] {
            deliver(&mut rt, &replay, e);
        }
        assert_eq!(rt.state.b.tabs, tabs);
        assert_eq!(rt.state.b.current().active, Some(a));
        let sent = sent_by(&mut rt, &replay, |rt| deliver(rt, &replay, end));
        assert_eq!(sent, [let_go(1)]);
        let sent = sent_by(&mut rt, &replay, undo);
        assert!(sent.iter().any(|c| matches!(c, Command::CreateTab { tab, .. } if *tab == b.0)), "Undo loads its address: {sent:?}");
        deliver(&mut rt, &replay, Event::LoadFailed(b.0, String::new()));
        let sent = sent_by(&mut rt, &replay, |rt| rt.state.close(b));
        assert_eq!(sent, [Command::CloseTab(b.0)]);
    }
}

/// The person's mute comes back with the page, which was silent while it waited.
#[test]
fn a_muted_tab_comes_back_muted() {
    let (mut rt, replay) = live();
    let t = open(&mut rt, "https://a.example/");
    rt.state.toggle_tab_mute(t);
    rt.state.close(t);
    answer(&mut rt, &replay, 1, "typing");
    let sent = sent_by(&mut rt, &replay, undo);
    assert!(rt.state.audio.is_tab_muted(t));
    assert!(!sent.contains(&Command::SetAudioMuted { tab: t.0, muted: false }), "{sent:?}");
}

/// A whole-browser Undo stays on offer while pages only report about themselves, and not once the
/// person changed something else.
#[test]
fn page_news_does_not_end_a_folders_undo_but_an_edit_does() {
    let (mut rt, replay) = live();
    let sp = rt.state.b.active_space;
    let (a, front) = (open(&mut rt, "https://a.example/"), open(&mut rt, "https://front.example/"));
    let fid = rt.state.b.create_folder(sp, "Trip", Section::Regular, &[a]).unwrap();
    rt.state.close_folder_tabs(fid);
    assert!(matches!(rt.state.undo.as_ref().map(|u| &u.kind), Some(UndoKind::Snapshot { .. })));
    deliver(&mut rt, &replay, Event::Url(front.0, "https://front.example/next".into()));
    assert!(rt.state.can_undo_move());
    rt.state.b.rename_space(sp, "Home").unwrap();
    assert!(!rt.state.can_undo_move());
    let sent = sent_by(&mut rt, &replay, settle);
    assert!(!sent.contains(&let_go(1)), "its page still waits for ⇧⌘T: {sent:?}");
}

/// The shelf says a page's text is still there while it is, on a closed tab, a folder and a Space,
/// and gives it back. It stops saying so the moment the page goes, and deleting ends it at once.
#[test]
fn the_shelf_says_when_text_is_still_there() {
    let (mut rt, replay) = live();
    let sp = rt.state.b.active_space;
    let says = |rt: &Runtime<State>, name: &str| rt.state.shelf_rows("").into_iter().find(|r| r.title == name).unwrap_or_else(|| panic!("{name} on the shelf")).subtitle;
    let (a, b, c) = (open(&mut rt, "https://a.example/"), open(&mut rt, "https://b.example/"), open(&mut rt, "https://c.example/"));
    rt.state.close(a);
    assert!(!says(&rt, "a.example").contains("kept"), "not before the page has said so");
    rt.update(|s, tx| s.open_shelf(tx));
    settle(&mut rt);
    answer(&mut rt, &replay, 1, "typing");
    assert!(says(&rt, "a.example").contains("Shelved tab · Text kept for now"));
    let fid = rt.state.b.create_folder(sp, "Trip", Section::Regular, &[b, c]).unwrap();
    rt.state.let_go_folder(fid);
    answer(&mut rt, &replay, 2, "guarded");
    answer(&mut rt, &replay, 3, "");
    assert!(says(&rt, "Trip").contains("Shelved folder · Page kept for now"));

    let folder = rt.state.b.archived_folders[0].id;
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.restore_from_shelf(lointain_core::shelf::ShelfId::Folder(folder)));
    assert!(sent.contains(&back(2, rt.state.b.current().folders[0].tabs[0])), "{sent:?}");
    let id = rt.state.closed[0].id;
    let sent = sent_by(&mut rt, &replay, |rt| assert!(rt.state.delete_from_shelf(lointain_core::shelf::ShelfId::Tab(id))));
    assert_eq!(sent, [let_go(1)], "deleting does not wait");

    // Left alone, the words go with the page.
    let fid = rt.state.b.current().folders[0].id;
    rt.state.let_go_folder(fid);
    answer(&mut rt, &replay, 4, "typing");
    rt.frame(1.0);
    assert!(says(&rt, "Trip").contains("Text kept for now"));
    rt.frame(lointain::held::HELD_FOR);
    assert!(!says(&rt, "Trip").contains("kept for now"));
}

/// Two busy tabs in private browsing: their text comes back while the session lasts, and never
/// shows on the shelf from outside.
#[test]
fn a_private_page_never_shows_on_the_shelf() {
    let (mut rt, replay) = live();
    rt.state.open_private();
    let (_, b) = (open(&mut rt, "https://a.example/"), open(&mut rt, "https://secret.example/"));
    rt.state.close(b);
    answer(&mut rt, &replay, 1, "typing");
    assert!(rt.state.shelf_rows("").is_empty(), "out of reach inside");
    rt.state.open_private(); // ⇧⌘N steps back out; the session goes on
    settle(&mut rt);
    assert!(!rt.state.b.in_private() && rt.state.held.tabs() == [b]);
    assert!(rt.state.shelf_rows("").iter().all(|r| !format!("{r:?}").contains("secret")));
}

/// The keys for keeping and letting go, as Chromium's side hands them over once the page has left
/// them (`Event::Shortcut`): ⌃D keeps the folder and touches no page; ⌃W lets the folder go, its
/// pages waiting for Undo; with no folder left, nothing is sent at all.
#[test]
fn the_folder_keys_a_page_left_keep_and_let_go_of_the_folder_on_screen() {
    let (mut rt, replay) = live();
    let tabs = [open(&mut rt, "https://a.example/"), open(&mut rt, "https://b.example/")];
    let sp = rt.state.b.active_space;
    rt.state.b.create_folder(sp, "Trip", Section::Regular, &tabs).unwrap();
    let key = |id: &'static str| move |rt: &mut Runtime<State>, replay: &RefCell<Replay>| shortcut(rt, replay, id);
    let kept = sent_by(&mut rt, &replay, |rt| key("folder.keep")(rt, &replay));
    assert_eq!(rt.state.b.active_folder().map(|f| f.section), Some(Section::Kept));
    assert!(!kept.iter().any(|c| matches!(c, Command::HoldTab { .. } | Command::CloseTab(_))), "{kept:?}");
    let gone = sent_by(&mut rt, &replay, |rt| key("folder.let_go")(rt, &replay));
    let held: Vec<u64> = gone.iter().filter_map(|c| if let Command::HoldTab { tab, .. } = c { Some(*tab) } else { None }).collect();
    assert_eq!(held, tabs.map(|t| t.0));
    assert_eq!(rt.state.b.archived_folders.len(), 1);
    let none = sent_by(&mut rt, &replay, |rt| key("folder.let_go")(rt, &replay));
    assert!(none.is_empty(), "{none:?}");
    undo(&mut rt);
    settle(&mut rt);
    assert!(rt.state.b.current().folders.iter().any(|f| f.name == "Trip") && rt.state.b.archived_folders.is_empty());
}

/// Auto-expiring a shelved Space past `[shelf] keep_days` releases its held pages BEFORE sending
/// `Command::DropJar(jar)`, removing the expired Space cleanly from `b.archived`.
#[test]
fn shelf_auto_expiry_releases_held_pages_and_drops_jar() {
    let (mut rt, replay) = live();
    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    let jar = rt.state.b.space_jar(work).unwrap();
    rt.state.switch_space(work);
    let _t = open(&mut rt, "https://work.example/draft");

    // Archive Work at T0 with a live page kept as a held page.
    let t0 = lointain_core::session::unix_now_secs();
    rt.state.history_ui.fixed_clock = Some((t0, 0));
    rt.state.archive_space(work);
    answer(&mut rt, &replay, 1, "typing");
    assert_eq!(rt.state.b.archived.len(), 1);
    assert!(!rt.state.held.tabs().is_empty(), "archived Space holds its live page");

    // Clear Undo toast so shelf auto-expiry isn't deferred by BUSY, configure keep_days = 7,
    // and let the 600s `SETTLE` debounce after changing keep_days pass before advancing the clock.
    rt.state.dismiss_toast();
    rt.state.undo = None;
    let _ = rt.state.set_setting("shelf.keep_days", lointain_core::config_edit::TomlValue::Int(7));
    rt.update(|s, tx| lointain::shelf::poll(s, 10_000.0, tx));
    rt.update(|s, tx| lointain::shelf::poll(s, 11_000.0, tx));
    assert_eq!(rt.state.b.archived.len(), 1, "not expired at T0");

    // Advance clock past keep_days (10 days later) and poll after CHECK_EVERY.
    rt.state.history_ui.fixed_clock = Some((t0 + 10 * 86_400, 0));
    let sent = sent_by(&mut rt, &replay, |rt| {
        rt.update(|s, tx| lointain::shelf::poll(s, 20_000.0, tx));
    });
    assert!(rt.state.b.archived.is_empty(), "expired Space removed from shelf");
    assert!(rt.state.held.tabs().is_empty(), "held page released on expiry");
    let at = |c: &Command| sent.iter().position(|s| s == c).unwrap_or_else(|| panic!("{c:?} missing in {sent:?}"));
    assert!(
        at(&let_go(1)) < at(&Command::DropJar(jar.0)),
        "held page must be closed before DropJar: {sent:?}"
    );
}
