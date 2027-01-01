use lointain_core::HeldPage;
use super::*;
use lointain::drag::UndoKind;
use lointain_core::{Section, SpaceId};
use lointain_engine::PageKey;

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
    Command::PromoteTab { from: PageKey::Held(HeldPage(n)), to: tab.into() }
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
        assert_eq!(sent.iter().any(|c| matches!(c, Command::CreateTab { tab, .. } if *tab == t.into())), !stays, "{why}: {sent:?}");
        assert!(rt.state.pages.is_live(t));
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
        deliver(&mut rt, &replay, Event::Title(t.into(), title.into()));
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
    assert!(rt.state.pages.is_live(tabs[1]) && !rt.state.pages.is_live(tabs[0]));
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
        deliver(&mut rt, &replay, Event::Title(front.into(), "Loaded since".into()));
        deliver(&mut rt, &replay, Event::Loading { tab: front.into(), loading: false, back: false, forward: false, secure: true });
        assert_eq!(rt.state.held.tabs(), vec![tabs[1]], "{how}");
        let sent = sent_by(&mut rt, &replay, undo);
        let f = rt.state.b.current().folders.iter().find(|f| f.name == "Trip").unwrap_or_else(|| panic!("{how}: the folder is back")).tabs.clone();
        assert!(sent.contains(&back(2, f[1])), "{how}: {sent:?}");
        assert_eq!(rt.state.b.tab(f[1]).map(|t| (t.url.as_str(), t.open)), Some(("https://b.example/", true)), "{how}");
        assert!(rt.state.pages.is_live(f[1]) && !rt.state.pages.is_live(f[0]), "{how}: the other loads when shown");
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
    assert_eq!(rt.state.pages.jar(again), Some(jar));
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
        deliver(&mut rt, &replay, Event::Url(t.into(), "https://a.example/draft".into()));
        rt.state.close(t);
        answer(&mut rt, &replay, 1, "typing");
        assert!(rt.state.b.tab(t).is_some_and(|t| !t.open), "the row stays, closed");
        if reopened {
            rt.state.select(t);
            settle(&mut rt);
            assert!(rt.state.pages.is_live(t));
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
    deliver(&mut rt, &replay, Event::Title(PageKey::Held(HeldPage(1)), "Draft (1)".into()));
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
    assert!(at(&let_go(3)) < at(&Command::EndPrivate) && at(&Command::CloseTab(a.into())) < at(&Command::EndPrivate));
    assert_eq!(rt.state.held.tabs(), vec![normal], "a normal Space's page is not the session's: it stays");
    assert!(rt.state.undo.is_none() && rt.state.closed.iter().all(|c| c.tab.id == normal));

    rt.state.open_private();
    let only = open(&mut rt, "https://a.example/");
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.close(only));
    assert!(sent.contains(&Command::CloseTab(only.into())) && sent.contains(&Command::EndPrivate), "{sent:?}");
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
    for end in [Event::Crashed(PageKey::Held(HeldPage(1))), Event::Closed(PageKey::Held(HeldPage(1)))] {
        let (mut rt, replay) = live();
        let (a, b) = (open(&mut rt, "https://a.example/"), open(&mut rt, "https://b.example/"));
        rt.state.close(b);
        answer(&mut rt, &replay, 1, "typing");
        let tabs = rt.state.b.tabs.clone();
        for e in [
            Event::Url(PageKey::Held(HeldPage(1)), "https://b.example/2".into()),
            Event::PageFocused(PageKey::Held(HeldPage(1))),
            Event::OpenTab { from: PageKey::Held(HeldPage(1)), url: "https://ad.example/".into(), foreground: true, private: false },
        ] {
            deliver(&mut rt, &replay, e);
        }
        assert_eq!(rt.state.b.tabs, tabs);
        assert_eq!(rt.state.b.current().active, Some(a));
        let sent = sent_by(&mut rt, &replay, |rt| deliver(rt, &replay, end));
        assert_eq!(sent, [let_go(1)]);
        let sent = sent_by(&mut rt, &replay, undo);
        assert!(sent.iter().any(|c| matches!(c, Command::CreateTab { tab, .. } if *tab == b.into())), "Undo loads its address: {sent:?}");
        deliver(&mut rt, &replay, Event::LoadFailed(b.into(), String::new()));
        let sent = sent_by(&mut rt, &replay, |rt| rt.state.close(b));
        assert_eq!(sent, [Command::CloseTab(b.into())]);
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
    assert!(!sent.contains(&Command::SetAudioMuted { tab: t.into(), muted: false }), "{sent:?}");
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
    deliver(&mut rt, &replay, Event::Url(front.into(), "https://front.example/next".into()));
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
    let held: Vec<TabId> = gone.iter().filter_map(|c| if let Command::HoldTab { tab, .. } = c { tab.tab() } else { None }).collect();
    assert_eq!(held, tabs);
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

// ---- what a kept page carries and what ends its wait ----------------------------------------------------------

/// Held pages snapshot and preserve full per-page metadata (`nav`, `secure`, `zoom`, `favicons`,
/// `favicon_origin`, `audio`), absorb live Chromium updates while waiting under their held keys
/// without mutating any open tab, and restore the updated metadata on `PromoteTab`.
#[test]
fn held_page_preserves_metadata_and_absorbs_live_updates_across_promote() {
    let (mut rt, replay) = live();
    let other = open(&mut rt, "https://other.example/");
    let t = open(&mut rt, "https://draft.example/start");
    let px = rune::Pixels::from_rgba(1, 1, vec![7, 8, 9, 255]);
    rt.update(|s, _| {
        s.pages.set_nav(t, lointain::state::Nav { back: true, forward: true });
        s.pages.set_secure(t, true);
        s.pages.set_zoom(t, lointain::zoom::ZoomLevel { percent: 150, can_in: true, can_out: true });
        s.favicons.insert(t, px.clone());
        s.favicon_origin.insert(t, "https://draft.example".into());
        s.toggle_tab_mute(t);
    });
    settle(&mut rt);

    rt.state.close(t);
    answer(&mut rt, &replay, 1, "typing");
    assert!(rt.state.pages.nav(t).is_none() && rt.state.pages.secure(t).is_none() && rt.state.pages.zoom(t).is_none());
    assert!(!rt.state.favicons.contains_key(&t) && !rt.state.favicon_origin.contains_key(&t));

    // Deliver live updates to the held key while it waits; open tab `other` stays untouched.
    let held_key = PageKey::Held(HeldPage(1));
    for ev in [
        Event::Url(held_key, "https://draft.example/saved.pdf#navpanes=0".into()),
        Event::Title(held_key, "Saved draft".into()),
        Event::Loading { tab: held_key, loading: false, back: true, forward: false, secure: false },
        Event::Zoom { tab: held_key, percent: 125, can_in: true, can_out: false },
        Event::Audio { tab: held_key, playing: true },
    ] {
        deliver(&mut rt, &replay, ev);
    }
    assert_eq!(rt.state.b.tab(other).map(|x| x.url.as_str()), Some("https://other.example/"));
    assert!(rt.state.pages.zoom(other).is_none() && !rt.state.audio.is_playing(other));

    // Undo promotes the held page back with all updated metadata intact.
    let sent = sent_by(&mut rt, &replay, undo);
    assert!(sent.contains(&back(1, t)), "{sent:?}");
    let restored = rt.state.b.tab(t).expect("tab restored");
    assert_eq!(restored.url, "https://draft.example/saved.pdf");
    assert_eq!(restored.title, "Saved draft");
    assert!(!restored.loading);
    assert_eq!(rt.state.pages.nav(t).map(|n| (n.back, n.forward)), Some((true, false)));
    assert_eq!(rt.state.pages.secure(t), Some(false));
    assert_eq!(rt.state.pages.zoom(t), Some(lointain::zoom::ZoomLevel { percent: 125, can_in: true, can_out: false }));
    assert!(rt.state.favicons.contains_key(&t), "favicon preserved across hold/promote");
    assert_eq!(rt.state.favicon_origin.get(&t).map(String::as_str), Some("https://draft.example"));
    assert!(rt.state.audio.is_tab_muted(t), "mute preserved across hold/promote");
    assert!(rt.state.audio.is_playing(t), "audio playing updated while held and restored");

    // Second close + Undo WITHOUT live events while held proves `hold_or_close` itself captured
    // `zoom`, `nav`, `secure`, and audio mute (not merely overwritten by `on_held_event`).
    rt.state.close(t);
    answer(&mut rt, &replay, 2, "typing");
    let sent = sent_by(&mut rt, &replay, undo);
    assert!(sent.contains(&back(2, t)), "{sent:?}");
    assert_eq!(rt.state.pages.zoom(t), Some(lointain::zoom::ZoomLevel { percent: 125, can_in: true, can_out: false }), "hold_or_close preserved zoom without live update");
    assert_eq!(rt.state.pages.nav(t).map(|n| (n.back, n.forward)), Some((true, false)));
    assert_eq!(rt.state.pages.secure(t), Some(false));
    assert!(rt.state.audio.is_tab_muted(t));
}

/// Edge cases for held-page liveness and reaping:
/// - Unreasoned `Busy { busy: true }` (e.g. CDP error, no `BusyReason`) keeps the page held;
/// - `LoadFailed` on a held page releases it immediately;
/// - Silent unanswered pages do not count toward `HELD_MAX` before `ANSWER_GRACE` (5 s), but do
///   count and evict older held pages once `ANSWER_GRACE` has elapsed.
#[test]
fn held_page_edge_cases_error_answer_load_failed_and_answer_grace_reaping() {
    use lointain::held::HELD_MAX;
    let (mut rt, replay) = live();

    // 1. Unreasoned Busy(true) keeps the page held with generic shelf note.
    let err_tab = open(&mut rt, "https://err.example/");
    rt.state.close(err_tab);
    deliver(&mut rt, &replay, Event::Busy { tab: PageKey::Held(HeldPage(1)), req: 1, busy: true });
    assert_eq!(rt.state.held.tabs(), vec![err_tab]);
    let note = rt.state.shelf_rows("").into_iter().find(|r| r.title == "err.example").unwrap().subtitle;
    assert!(note.contains("Page kept for now"), "unreasoned busy gets generic note: {note}");

    // 2. LoadFailed while held immediately releases the page.
    let sent = sent_by(&mut rt, &replay, |rt| deliver(rt, &replay, Event::LoadFailed(PageKey::Held(HeldPage(1)), "https://err.example/".into())));
    assert_eq!(sent, [let_go(1)]);
    assert!(rt.state.held.is_empty());

    // 3. After ANSWER_GRACE (5 s), silent unanswered held pages count toward HELD_MAX and evict
    //    older held pages once Undo is dismissed.
    let old_tabs: Vec<TabId> = (0..HELD_MAX).map(|i| open(&mut rt, &format!("https://old{i}.example/"))).collect();
    close_selected(&mut rt, &old_tabs);
    for i in 0..HELD_MAX {
        answer(&mut rt, &replay, (2 + i) as u64, "typing");
    }
    rt.state.dismiss_toast();
    settle(&mut rt);
    assert_eq!(rt.state.held.tabs(), old_tabs);

    let silent = open(&mut rt, "https://silent.example/");
    rt.state.close(silent);
    rt.state.dismiss_toast();
    settle(&mut rt);
    // Before ANSWER_GRACE (5 s): silent page does not evict any older held page.
    assert_eq!(rt.state.held.tabs().len(), HELD_MAX + 1);
    // Past ANSWER_GRACE: silent page counts toward HELD_MAX and evicts the oldest held page.
    let sent = sent_by(&mut rt, &replay, |rt| { rt.frame(6.0); });
    assert!(sent.contains(&let_go(2)), "oldest held page evicted once silent page passes ANSWER_GRACE: {sent:?}");
    assert_eq!(rt.state.held.tabs().len(), HELD_MAX);
    assert!(rt.state.held.tabs().contains(&silent) && !rt.state.held.tabs().contains(&old_tabs[0]));
}

/// Cross-jar safety on restore and reopen:
/// - Restoring a shelved folder into a Space with a different cookie jar closes the held page
///   instead of promoting it across jars (`fits()` returns false), and selecting the tab opens
///   afresh in the target Space's jar.
/// - Reopening a closed tab via `restore_from_shelf` into a Space with a different cookie jar
///   likewise closes the held page instead of promoting across jars.
#[test]
fn restoring_shelved_folder_or_reopening_tab_into_different_jar_closes_held_page_and_opens_afresh() {
    let (mut rt, replay) = live();
    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    let personal = rt.state.b.spaces.iter().find(|s| s.name == "Personal").unwrap().id;
    rt.state.switch_space(work);

    // 1. Folder archived from Work (jar 1), then Work archived -> restoring folder lands in
    //    Personal (jar 0). Held page from jar 1 must be closed, NEVER promoted into jar 0.
    let ftab = open(&mut rt, "https://work-folder.example/");
    let fid = rt.state.b.create_folder(work, "WorkDocs", Section::Regular, &[ftab]).unwrap();
    rt.state.let_go_folder(fid);
    answer(&mut rt, &replay, 1, "typing");
    assert_eq!(rt.state.held.tabs(), vec![ftab]);

    // Also close a standalone Work tab (jar 1) so it waits in `closed` with a held page.
    let wtab = open(&mut rt, "https://work-tab.example/");
    rt.state.close(wtab);
    answer(&mut rt, &replay, 2, "typing");
    let closed_id = rt.state.closed.last().unwrap().id;

    // Archive Work so Work is gone from live Spaces (its jar 1 is still preserved on the shelf).
    rt.state.archive_space(work);
    assert_eq!(rt.state.b.active_space, personal);
    assert_eq!(rt.state.held.tabs(), vec![ftab, wtab]);

    // Restore folder -> falls back to Personal (jar 0) -> closes held page 1 without PromoteTab.
    let folder_aid = rt.state.b.archived_folders[0].id;
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.restore_archived_folder(folder_aid));
    assert!(sent.contains(&let_go(1)), "jar mismatch must close held page: {sent:?}");
    assert!(!sent.iter().any(|c| matches!(c, Command::PromoteTab { from, .. } if *from == PageKey::Held(HeldPage(1)))), "must never PromoteTab across jars: {sent:?}");
    let restored_tab = rt.state.b.current().folders[0].tabs[0];
    assert!(!rt.state.pages.is_live(restored_tab), "restored tab starts asleep for target jar");
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.select(restored_tab));
    assert!(sent.contains(&Command::CreateTab { tab: restored_tab.into(), url: "https://work-folder.example/".into(), jar: 0 }), "opens fresh in Personal jar 0: {sent:?}");

    // 2. Restore closed Work tab directly into Personal (jar 0) -> closes held page 2 and opens
    //    fresh in Personal jar 0.
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.restore_from_shelf(lointain_core::shelf::ShelfId::Tab(closed_id)));
    assert!(sent.contains(&let_go(2)), "jar mismatch on reopen must close held page: {sent:?}");
    assert!(!sent.iter().any(|c| matches!(c, Command::PromoteTab { from, .. } if *from == PageKey::Held(HeldPage(2)))), "must never PromoteTab across jars: {sent:?}");
    let reopened = rt.state.b.current().active.unwrap();
    assert!(sent.contains(&Command::CreateTab { tab: reopened.into(), url: "https://work-tab.example/".into(), jar: 0 }), "reopened tab opens fresh in jar 0: {sent:?}");
    assert_eq!(rt.state.pages.jar(reopened), Some(Some(lointain_core::JarId::ORIGINAL)));
}

/// Late Chromium events addressed to an already-released or already-promoted held key
/// must be silently swallowed with zero commands sent, zero tabs created, and zero corruption to
/// the promoted tab.
#[test]
fn late_events_for_released_or_promoted_held_key_are_ignored_without_corruption() {
    let (mut rt, replay) = live();
    let t1 = open(&mut rt, "https://one.example/");
    let t2 = open(&mut rt, "https://two.example/");

    // Held key 1: released via Busy(false).
    rt.state.close(t1);
    answer(&mut rt, &replay, 1, "");
    assert!(rt.state.held.is_empty());

    // Held key 2: promoted back to t2 via Undo.
    rt.state.close(t2);
    answer(&mut rt, &replay, 2, "typing");
    undo(&mut rt);
    settle(&mut rt);
    assert!(rt.state.held.is_empty() && rt.state.b.tab(t2).is_some());

    let tabs_before = rt.state.b.tabs.clone();
    let sent = sent_by(&mut rt, &replay, |rt| {
        for key in [PageKey::Held(HeldPage(1)), PageKey::Held(HeldPage(2))] {
            for ev in [
                Event::Url(key, "https://late.example/".into()),
                Event::Title(key, "Late title".into()),
                Event::Loading { tab: key, loading: true, back: true, forward: true, secure: false },
                Event::BusyReason { tab: key, req: 99, why: "typing".into() },
                Event::Busy { tab: key, req: 99, busy: true },
                Event::Crashed(key),
                Event::LoadFailed(key, "https://late.example/".into()),
                Event::Closed(key),
                Event::Audio { tab: key, playing: true },
                Event::Zoom { tab: key, percent: 200, can_in: true, can_out: true },
                Event::OpenTab { from: key, url: "https://popup.example/".into(), foreground: true, private: false },
            ] {
                deliver(rt, &replay, ev);
            }
        }
    });
    assert!(sent.is_empty(), "late events on gone held keys must send no commands: {sent:?}");
    assert_eq!(rt.state.b.tabs, tabs_before, "late held events must not mutate or create tabs");
    assert!(rt.state.held.is_empty());
    assert!(rt.state.pages.zoom(t2).is_none() && !rt.state.audio.is_playing(t2));
}

/// App-side download survival across tab closure: a held page answering "downloading" stays held,
/// `forget_tab` preserves `download_jars` so Retry remains available in the originating Space's jar
/// even after the held page expires, and subsequent `Event::Download` updates (matched by
/// download `id` in `downloads::on_event`) finish cleanly with a "Downloaded" toast after tab
/// self-close.
///
/// Headless limit: live CEF's `TABS -> LINGERING` window move, `let_lingering_page_go`, and
/// `ask_busy`'s live-page download no-freeze early return require live CEF browsers (covered by
/// `scripts/break-live.sh 55-clingy-closed-page 56-clingy-downloading`, not this replay test).
#[test]
fn download_survives_held_page_closure_and_preserves_retry_jar() {
    use lointain_engine::{Download, DownloadState};
    let (mut rt, replay) = live();
    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    let work_jar = rt.state.b.space_jar(work).unwrap();
    rt.state.switch_space(work);
    let t = open(&mut rt, "https://work.example/report");

    // Start a download on Work's tab.
    deliver(
        &mut rt,
        &replay,
        Event::Download(Download {
            id: 701,
            tab: Some(t.into()),
            name: "report.pdf".into(),
            path: "/tmp/report.pdf".into(),
            received: 200,
            total: 1000,
            speed: 100,
            state: DownloadState::Going,
            url: "https://work.example/report.pdf".into(),
            private: false,
        }),
    );
    assert_eq!(rt.state.download_jars.get(&701).copied(), Some(work_jar));

    // Close the tab -> held page reports "downloading" -> stays held (never closed prematurely).
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.close(t));
    assert_eq!(sent, [hold(t.0, 1)]);
    let sent = sent_by(&mut rt, &replay, |rt| answer(rt, &replay, 1, "downloading"));
    assert!(!sent.contains(&let_go(1)), "downloading held page must stay held: {sent:?}");
    assert_eq!(rt.state.held.tabs(), vec![t]);
    assert_eq!(rt.state.download_jars.get(&701).copied(), Some(work_jar), "forget_tab preserves download_jars");

    // Even after the held page expires, subsequent download updates (matched by download `id` in
    // `downloads::on_event`) still update the surviving row and Retry still knows Work's jar.
    rt.state.dismiss_toast();
    rt.frame(lointain::held::HELD_FOR + 1.0);
    assert!(rt.state.held.is_empty());

    deliver(
        &mut rt,
        &replay,
        Event::Download(Download {
            id: 701,
            tab: Some(t.into()),
            name: "report.pdf".into(),
            path: "/tmp/report.pdf".into(),
            received: 500,
            total: 1000,
            speed: 100,
            state: DownloadState::Failed,
            url: "https://work.example/report.pdf".into(),
            private: false,
        }),
    );
    let item = rt.state.downloads.iter().find(|d| d.id == 701).expect("download row survives tab close");
    assert_eq!(item.state, DownloadState::Failed);
    assert!(lointain::downloads::can_retry(&rt.state, item), "Retry stays available via preserved download_jars");

    // A second download whose tab self-closes (`Event::Closed` -> `close_for_good`) still
    // completes cleanly and posts its "Downloaded" toast.
    let t2 = open(&mut rt, "https://work.example/data");
    deliver(
        &mut rt,
        &replay,
        Event::Download(Download {
            id: 702,
            tab: Some(t2.into()),
            name: "data.csv".into(),
            path: "/tmp/data.csv".into(),
            received: 100,
            total: 1000,
            speed: 200,
            state: DownloadState::Going,
            url: "https://work.example/data.csv".into(),
            private: false,
        }),
    );
    deliver(&mut rt, &replay, Event::Closed(t2.into()));
    assert!(rt.state.b.tab(t2).is_none());
    deliver(
        &mut rt,
        &replay,
        Event::Download(Download {
            id: 702,
            tab: Some(t2.into()),
            name: "data.csv".into(),
            path: "/tmp/data.csv".into(),
            received: 1000,
            total: 1000,
            speed: 0,
            state: DownloadState::Done,
            url: "https://work.example/data.csv".into(),
            private: false,
        }),
    );
    assert_eq!(rt.state.downloads.iter().find(|d| d.id == 702).map(|d| d.state), Some(DownloadState::Done));
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Downloaded data.csv"));
}

// ---- a kept link taking an earlier page back ------------------------------------------------------------------

/// Invariant: when Undo swaps a kept link back to an older held page (`set_newer_page_aside` +
/// `install_restored_page`), the newer page's `nav` state is cleared so back/forward buttons do not leak from
/// the discarded page.
#[test]
fn kept_link_swap_clears_nav_on_undo() {
    let (mut rt, replay) = live();
    let t = open(&mut rt, "https://kept.example/start");
    rt.state.b.keep_tab(t).unwrap();
    rt.state.close(t);
    answer(&mut rt, &replay, 1, "typing");

    rt.state.select(t);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Loading { tab: t.into(), loading: false, back: false, forward: true, secure: true });
    assert_eq!(rt.state.pages.nav(t).map(|n| (n.back, n.forward)), Some((false, true)));
    // Hover a link with Find closed (`bar.open == false`, so `link_status::reconcile` will not
    // clear it on its own): `hold_or_close` must clear the discarded newer page's link status.
    deliver(&mut rt, &replay, Event::LinkStatus { tab: t.into(), url: "https://newer-hover.example/".into(), pointer: None });
    assert!(rt.state.link_status.active.is_some(), "link status active right before Undo");

    undo(&mut rt);
    settle(&mut rt);
    assert_eq!(rt.state.pages.nav(t).map(|n| (n.back, n.forward)), None, "set_newer_page_aside must clear newer page's nav on Undo");
    assert_eq!(rt.state.link_status.active, None, "hold_or_close must clear newer page's link_status on kept-link Undo swap");
}

/// Regression (PR A2): when Undo swaps a kept link back to an older held page whose `zoom` or
/// `secure` was `None`, replacing the live page record atomically drops the discarded newer
/// page's `zoom`, `secure`, `pending`, `transient_download`, and `hint_questions`.
#[test]
fn kept_link_swap_clears_newer_zoom_secure_and_pending() {
    let (mut rt, replay) = live();
    let t = open(&mut rt, "https://kept.example/start");
    rt.state.b.keep_tab(t).unwrap();
    assert!(rt.state.pages.zoom(t).is_none() && rt.state.pages.secure(t).is_none());
    rt.state.close(t);
    answer(&mut rt, &replay, 1, "typing");

    rt.state.select(t);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Loading { tab: t.into(), loading: false, back: false, forward: true, secure: true });
    deliver(&mut rt, &replay, Event::Zoom { tab: t.into(), percent: 150, can_in: true, can_out: true });
    deliver(&mut rt, &replay, Event::Audio { tab: t.into(), playing: true });
    rt.state.toggle_tab_mute(t);
    rt.state.pages.mark_transient_download(t);
    rt.state.pages.record_hint_question(999, t);
    rt.update(|s, tx| {
        lointain::find::open(s, tx);
        s.bar.query = rune::TextEdit::new("draft");
    });
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Found { tab: t.into(), count: 4, active: 2, last: true });
    assert_eq!(rt.state.find.tab, Some(t));
    assert_eq!(rt.state.find.found, Some(lointain::find::Found { count: 4, active: 2 }));
    rt.state.navigate_active("https://kept.example/pending");
    settle(&mut rt);
    // Seed newer page's icon and hover-preview thumbnail right before Undo (after `navigate_active`)
    // so `install_restored_page` itself must clear them when restoring the iconless, silent, unmuted draft.
    let newer_px = rune::Pixels::from_rgba(1, 1, vec![11, 22, 33, 255]);
    let newer_nav_gen = rt.state.hover_preview.nav_gen(t);
    let newer_url = rt.state.b.tab(t).unwrap().url.clone();
    rt.state.favicons.insert(t, newer_px.clone());
    rt.state.favicon_origin.insert(t, "https://newer-site.example".into());
    rt.state.hover_preview.cache.insert(t, newer_url.clone(), newer_nav_gen, newer_px, 4);
    assert!(rt.state.audio.is_playing(t) && rt.state.audio.is_tab_muted(t));
    assert!(rt.state.favicons.contains_key(&t) && rt.state.favicon_origin.contains_key(&t));
    assert!(rt.state.hover_preview.cache.peek(t, &newer_url, newer_nav_gen).is_some());
    // Set hovered link status right before Undo (after opening Find / navigating) so `hold_or_close`
    // itself is what clears it.
    rt.state.link_status.active = Some(lointain::link_status::ActiveStatus {
        tab: t,
        raw_url: "https://newer-hover.example/".into(),
        formatted: lointain_core::link_status::format_link_url("https://newer-hover.example/").unwrap(),
        dodge_right: false,
    });
    assert!(rt.state.link_status.active.is_some(), "link status must still be active right before Undo");

    let sent = sent_by(&mut rt, &replay, undo);
    let mut leaked = Vec::new();
    if rt.state.pages.zoom(t).is_some() {
        leaked.push("zoom");
    }
    if rt.state.pages.secure(t).is_some() {
        leaked.push("secure");
    }
    if rt.state.pages.has_pending(t) {
        leaked.push("pending");
    }
    if rt.state.pages.is_transient_download(t) {
        leaked.push("transient_download");
    }
    if rt.state.pages.has_hint_question_for(t) {
        leaked.push("hint_questions");
    }
    if rt.state.link_status.active.is_some() {
        leaked.push("link_status");
    }
    if rt.state.find.found.is_some() {
        leaked.push("find.found");
    }
    if rt.state.audio.is_playing(t) || rt.state.audio.is_tab_muted(t) {
        leaked.push("audio");
    }
    if rt.state.favicons.contains_key(&t) || rt.state.favicon_origin.contains_key(&t) {
        leaked.push("favicon");
    }
    if rt.state.hover_preview.cache.peek(t, &newer_url, newer_nav_gen).is_some()
        || rt.state.hover_preview.nav_gen(t) == newer_nav_gen
    {
        leaked.push("hover_preview");
    }
    assert!(
        leaked.is_empty(),
        "kept-link Undo swap must clear all newer page metadata atomically; leaked: {leaked:?}"
    );
    let stop_pos = sent.iter().position(|c| c == &Command::StopFinding(t.into()));
    let hold_pos = sent.iter().position(|c| matches!(c, Command::HoldTab { tab, .. } if *tab == t.into()));
    assert!(
        matches!((stop_pos, hold_pos), (Some(s), Some(h)) if s < h),
        "hold_or_close must send StopFinding before HoldTab so held pages keep no stale highlights: {sent:?}"
    );
    assert!(
        sent.contains(&Command::Find { tab: t.into(), text: "draft".into(), forward: true, next: false }),
        "kept-link Undo swap with Find open must re-search the restored held page: {sent:?}"
    );
}

/// Regression (PR A2): if a kept link is closed with typed text, reopened, and the newer page
/// fails (`Event::LoadFailed` sets `recovery` and an owed History visit), pressing Undo atomically
/// drops the failed newer page record (including `recovery`), clears the failed page's owed
/// History visit (`forget_tab_visits`), and promotes the live held draft with no error screen left
/// covering it and no phantom History visit counted.
#[test]
fn undo_clears_error_screen_over_a_restored_kept_link() {
    let (mut rt, replay) = live();
    let draft_url = "https://kept-fail.example/draft";
    let t = open(&mut rt, draft_url);
    deliver(&mut rt, &replay, Event::Title(t.into(), "Draft comment".into()));
    deliver(&mut rt, &replay, Event::Loaded(t.into()));
    let visits_before = rt.state.history.iter().find(|e| e.url == draft_url).map(|e| e.visits).unwrap_or(0);
    assert_eq!(visits_before, 1, "initial draft load recorded 1 visit");

    rt.state.b.keep_tab(t).unwrap();
    rt.state.close(t);
    answer(&mut rt, &replay, 1, "typing");

    rt.state.select(t);
    settle(&mut rt);
    rt.state.navigate_active("https://kept-fail.example/broken");
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::LoadFailed(t.into(), "https://kept-fail.example/broken".into()));
    // Chromium reports the failed address while on the error page, marking an owed visit (`visit_owed`).
    deliver(&mut rt, &replay, Event::Url(t.into(), "https://kept-fail.example/broken".into()));
    assert!(rt.state.is_recovery_tab(t), "newer reopened page entered recovery state");
    let failed_texts = texts(&rt);
    assert!(
        failed_texts.iter().any(|s| s.contains("This page didn\u{2019}t load")),
        "drawn view shows recovery heading before Undo: {failed_texts:?}"
    );

    let sent = sent_by(&mut rt, &replay, |rt| {
        assert_eq!(rt.state.visible_toast().and_then(|t| t.action.clone()), Some(lointain_core::toast::ToastAction::Undo), "Undo is on offer");
        assert!(rt.state.can_undo_move(), "and can run");
        rt.update(|s, tx| {
            s.undo_move();
            tx.instant();
        });
    });
    assert!(sent.contains(&Command::CloseTab(t.into())), "failed newer page is closed (not held): {sent:?}");
    assert!(sent.contains(&Command::PromoteTab { from: PageKey::Held(HeldPage(1)), to: t.into() }), "held draft page is promoted back: {sent:?}");
    assert!(
        !rt.state.is_recovery_tab(t) && !rt.state.pages.is_failed(t),
        "Undo must clear the newer failed page's recovery screen when promoting the held draft"
    );
    let restored_texts = texts(&rt);
    assert!(
        !restored_texts.iter().any(|s| s.contains("This page didn\u{2019}t load")),
        "drawn view must not show recovery heading after Undo restores the held draft: {restored_texts:?}"
    );
    let row_texts = tab_row_texts(&rt, t.0);
    assert!(
        row_texts.iter().any(|s| s.contains("Draft comment")),
        "drawn sidebar row must show the restored draft's title after Undo: {row_texts:?}"
    );

    // When the restored draft subsequently reports `Event::Loaded`, the discarded failed page's
    // owed visit must not have leaked onto the draft and inflated History visits.
    deliver(&mut rt, &replay, Event::Loaded(t.into()));
    let visits_after = rt.state.history.iter().find(|e| e.url == draft_url).map(|e| e.visits).unwrap_or(0);
    assert_eq!(visits_after, visits_before, "Undo over a failed page must not leak an owed History visit onto the restored draft");
}

/// Regression (PR A2): if a kept link with typed text is closed, reopened, moved out of view, and
/// put to sleep (so its newer page is waiting on its final Snapshot in `sleep.snapping`), pressing
/// Undo within the 2-second snapshot window cancels that pending sleep so the restored draft is NOT
/// closed when the snapshot timeout elapses.
#[test]
fn undo_cancels_pending_sleep_on_replaced_kept_link() {
    let (mut rt, replay) = live();
    let other = open(&mut rt, "https://other.example/");
    let t = open(&mut rt, "https://kept-sleep.example/draft");
    deliver(&mut rt, &replay, Event::Loaded(t.into()));
    rt.state.b.keep_tab(t).unwrap();
    rt.state.close(t);
    answer(&mut rt, &replay, 1, "typing");

    // Reopen the kept link, let its newer page load, then switch away so it can be put to sleep.
    rt.state.select(t);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Loaded(t.into()));
    rt.state.select(other);
    settle(&mut rt);

    // Put the newer page to sleep: it enters `sleep.snapping` waiting up to 2s for a Snapshot.
    let now = rt.clock();
    assert!(rt.state.sleep_tab(t, now), "out-of-view loaded kept link starts sleeping");
    assert!(rt.state.sleep.is_snapping(t), "newer page is waiting for its final Snapshot");

    // Press Undo within the 2-second snapshot window: `install_restored_page` -> `sleep.woke(t)` must cancel
    // the newer page's pending sleep (`snapping` and `asked`).
    let sent = sent_by(&mut rt, &replay, |rt| {
        assert_eq!(rt.state.visible_toast().and_then(|t| t.action.clone()), Some(lointain_core::toast::ToastAction::Undo), "Undo is on offer");
        assert!(rt.state.can_undo_move(), "and can run");
        rt.update(|s, tx| {
            s.undo_move();
            tx.instant();
        });
    });
    assert!(sent.contains(&Command::PromoteTab { from: PageKey::Held(HeldPage(1)), to: t.into() }), "held draft is promoted back: {sent:?}");
    assert!(rt.state.pages.is_live(t), "restored draft is live");
    assert!(!rt.state.sleep.is_snapping(t), "Undo must cancel the newer page's pending sleep snapshot");

    // Advance the virtual clock past SNAPSHOT_WAIT_SECS (2.0s): the restored draft must stay live.
    let from = replay.borrow().sent.len();
    rt.frame(3.0);
    settle(&mut rt);
    let after = replay.borrow().sent[from..].to_vec();
    assert!(
        !after.contains(&Command::CloseTab(t.into())),
        "pending sleep from the discarded newer page must never close the restored draft: {after:?}"
    );
    assert!(rt.state.pages.is_live(t), "restored draft remains live after snapshot timeout elapses");
}

/// Regression (PR A3): when Undo swaps a kept link back to an older held page (`set_newer_page_aside`
/// + `install_restored_page`), any tab-bound page popovers (`site_info`, `zoom_popover`, `nav_history`) open on
/// the replaced newer page are detached immediately via `detach_page_ui` so stale popovers never
/// survive over the restored draft.
#[test]
fn kept_link_swap_closes_stale_site_info_zoom_and_nav_history_popovers() {
    let (mut rt, replay) = live();
    let t = open(&mut rt, "https://kept-popovers.example/draft");
    rt.state.b.keep_tab(t).unwrap();
    rt.state.close(t);
    answer(&mut rt, &replay, 1, "typing");

    // Reopen the kept link, load a newer page with zoom + back history, and open all three
    // tab-bound page popovers right before Undo.
    rt.state.select(t);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Loading { tab: t.into(), loading: false, back: true, forward: false, secure: true });
    deliver(&mut rt, &replay, Event::Zoom { tab: t.into(), percent: 150, can_in: true, can_out: true });
    rt.update(|s, tx| {
        s.open_zoom_popover(t, false, tx);
        s.nav_history.seed_open(
            t,
            lointain::nav_history::NavDirection::Back,
            [0.0, 0.0, 20.0, 20.0],
            false,
            vec![
                lointain_engine::NavHistoryEntry { id: 1, url: "https://kept-popovers.example/prev".into(), title: "Prev".into() },
                lointain_engine::NavHistoryEntry { id: 2, url: "https://kept-popovers.example/draft".into(), title: "Draft".into() },
            ],
            1,
        );
        s.sync_nav_history_host();
        s.site_info = Some(lointain::site_info::SiteInfo {
            tab: t,
            origin: "https://kept-popovers.example".into(),
            url: "https://kept-popovers.example/draft".into(),
            host: "kept-popovers.example".into(),
            private: false,
            secure: true,
            req: 1,
            step: lointain::site_info::Step::Overview,
            open_perm: None,
            options: Default::default(),
            permissions: None,
            cookies: None,
            storage_bytes: None,
            clearing: false,
            cleared: false,
            error: None,
            space: None,
        });
    });
    settle(&mut rt);
    assert!(rt.state.site_info.is_some() && rt.state.zoom_popover.is_some() && rt.state.nav_history.open.is_some());

    undo(&mut rt);
    settle(&mut rt);
    assert!(rt.state.site_info.is_none(), "Undo swap must close stale site_info bound to replaced page");
    assert!(rt.state.zoom_popover.is_none(), "Undo swap must close stale zoom_popover bound to replaced page");
    assert!(rt.state.nav_history.open.is_none(), "Undo swap must close stale nav_history bound to replaced page");
    assert!(!rt.state.zoom_host_open, "zoom host flag must sync closed");
    assert!(replay.borrow().host.contains(&Host::NavHistoryOpen(false)), "nav_history host must sync closed");
}

// ---- the link preview through Undo, moves and what comes back --------------------------------------------------

/// Regression (PR A3 Pass 1 finding 1): if a kept link is closed with typed text, reopened, and a
/// LinkPreview is opened from that newer page, pressing Undo closes the LinkPreview before
/// promoting and focusing the restored draft so keys never go underneath a lingering preview.
#[test]
fn kept_link_swap_closes_link_preview_opened_from_replaced_page() {
    let (mut rt, replay) = live();
    let t = open(&mut rt, "https://kept-preview.example/draft");
    rt.state.b.keep_tab(t).unwrap();
    rt.state.close(t);
    answer(&mut rt, &replay, 1, "typing");

    rt.state.select(t);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::LinkPreview { from: t.into(), url: "https://preview-over-kept.example/".into(), private: false });
    let preview_key = rt.state.link_preview.as_ref().expect("LinkPreview open over newer kept page").key;

    let sent = sent_by(&mut rt, &replay, undo);
    assert!(rt.state.link_preview.is_none(), "kept-link Undo swap must close LinkPreview bound to replaced page");
    let close_pos = sent.iter().position(|c| c == &Command::CloseTab(preview_key));
    let promote_pos = sent.iter().position(|c| matches!(c, Command::PromoteTab { to, .. } if *to == t.into()));
    assert!(
        matches!((close_pos, promote_pos), (Some(c), Some(p)) if c < p),
        "LinkPreview must close before restoring and focusing the swapped page: {sent:?}"
    );
}

/// Regression (PR A3 Pass 2 finding 1): closing tab B, opening a LinkPreview from neighbor tab A,
/// and then pressing Undo or ⇧⌘T (`reopen`) must close the LinkPreview from A BEFORE promoting
/// and focusing B so keys never go underneath a lingering preview.
#[test]
fn undo_and_reopen_close_link_preview_opened_from_neighbor_tab() {
    let (mut rt, replay) = live();
    let a = open(&mut rt, "https://neighbor-a.example/");
    let b = open(&mut rt, "https://closed-b.example/draft");

    // 1. Undo path: close B (held), open LinkPreview from neighbor A, then press Undo.
    rt.state.close(b);
    answer(&mut rt, &replay, 1, "typing");
    assert_eq!(rt.state.b.current().active, Some(a));
    deliver(&mut rt, &replay, Event::LinkPreview { from: a.into(), url: "https://preview-from-a.example/".into(), private: false });
    let lp1 = rt.state.link_preview.as_ref().expect("preview from A open").key;

    let sent = sent_by(&mut rt, &replay, undo);
    assert!(rt.state.link_preview.is_none(), "Undo must close LinkPreview opened from neighbor tab");
    let close_pos = sent.iter().position(|c| c == &Command::CloseTab(lp1));
    let promote_pos = sent.iter().position(|c| matches!(c, Command::PromoteTab { to, .. } if *to == b.into()));
    assert!(
        matches!((close_pos, promote_pos), (Some(c), Some(p)) if c < p),
        "neighbor LinkPreview must close before PromoteTab on Undo: {sent:?}"
    );

    // 2. ⇧⌘T (`reopen`) path: close B again (held), open LinkPreview from A, then call reopen().
    rt.state.close(b);
    answer(&mut rt, &replay, 2, "typing");
    deliver(&mut rt, &replay, Event::LinkPreview { from: a.into(), url: "https://preview-from-a-2.example/".into(), private: false });
    let lp2 = rt.state.link_preview.as_ref().expect("second preview from A open").key;

    let sent = sent_by(&mut rt, &replay, |rt| rt.state.reopen());
    assert!(rt.state.link_preview.is_none(), "reopen (⇧⌘T) must close LinkPreview opened from neighbor tab");
    let close_pos = sent.iter().position(|c| c == &Command::CloseTab(lp2));
    let promote_pos = sent.iter().position(|c| matches!(c, Command::PromoteTab { .. }));
    assert!(
        matches!((close_pos, promote_pos), (Some(c), Some(p)) if c < p),
        "neighbor LinkPreview must close before PromoteTab on reopen: {sent:?}"
    );

    // 3. Plain (unheld) closed tab reopened via ⇧⌘T (`reopen_closed` without `install_restored_page`):
    //    must still close an open LinkPreview from neighbor tab A before CreateTab/FocusPage.
    let c = open(&mut rt, "https://plain-closed-c.example/");
    rt.state.close(c);
    deliver(&mut rt, &replay, Event::Busy { tab: PageKey::Held(HeldPage(3)), req: 3, busy: false });
    assert!(rt.state.held.is_empty(), "plain closed tab was not held");
    deliver(&mut rt, &replay, Event::LinkPreview { from: a.into(), url: "https://preview-from-a-3.example/".into(), private: false });
    let lp3 = rt.state.link_preview.as_ref().expect("third preview from A open").key;

    let sent = sent_by(&mut rt, &replay, |rt| rt.state.reopen());
    assert!(rt.state.link_preview.is_none(), "reopen (⇧⌘T) of unheld tab must close neighbor LinkPreview");
    let close_pos = sent.iter().position(|c| c == &Command::CloseTab(lp3));
    let create_pos = sent.iter().position(|c| matches!(c, Command::CreateTab { url, .. } if url == "https://plain-closed-c.example/"));
    assert!(
        matches!((close_pos, create_pos), (Some(c), Some(p)) if c < p),
        "neighbor LinkPreview must close before CreateTab on unheld reopen: {sent:?}"
    );
}

/// What happens behind a link preview leaves it alone, keys and all: Spaces going back in order,
/// a background tab moved away or coming back, a closed page returning out of view.
#[test]
fn an_undo_elsewhere_leaves_the_link_preview_open_with_the_keys() {
    let (mut rt, replay) = live();
    let a = open(&mut rt, "https://under-preview.example/");
    let b = open(&mut rt, "https://elsewhere.example/");
    let d = open(&mut rt, "https://behind.example/draft");
    let e = open(&mut rt, "https://menu-moved.example/");
    rt.state.select(a);
    settle(&mut rt);
    let work = rt.state.b.new_space_background("Work");
    deliver(&mut rt, &replay, Event::LinkPreview { from: a.into(), url: "https://preview.example/".into(), private: false });
    let lp = rt.state.link_preview.as_ref().expect("preview open").key;
    let untouched = |rt: &Runtime<State>, sent: &[Command], what: &str| {
        assert_eq!(rt.state.link_preview.as_ref().map(|p| p.key), Some(lp), "{what}: the preview stays");
        let keys: Vec<&Command> = sent.iter().filter(|c| matches!(c, Command::FocusPage(_) | Command::FocusUi)).collect();
        assert!(!keys.is_empty() && keys.iter().all(|c| **c == Command::FocusPage(lp)), "{what}: it has the keys, nothing under it: {sent:?}");
    };

    assert!(rt.state.commit_space_reorder(work, 0));
    let sent = sent_by(&mut rt, &replay, undo);
    assert_eq!(rt.state.b.spaces.last().map(|s| s.id), Some(work), "the order is back");
    untouched(&rt, &sent, "reorder Spaces");

    let sent = sent_by(&mut rt, &replay, |rt| {
        rt.state.drop_tab(b, lointain::drag::Spot::Space(work));
        deliver(rt, &replay, Event::Busy { tab: b.into(), req: lointain::jars::MOVE_REQ_BASE + 1, busy: false });
    });
    assert_eq!(rt.state.b.tab(b).map(|t| t.space), Some(work), "moved");
    untouched(&rt, &sent, "a background tab moved to another Space");
    let sent = sent_by(&mut rt, &replay, undo);
    assert_ne!(rt.state.b.tab(b).map(|t| t.space), Some(work), "moved back");
    untouched(&rt, &sent, "a background tab back from another Space");

    let sent = sent_by(&mut rt, &replay, |rt| {
        rt.state.move_tab_to_space_by_id(e, work);
        deliver(rt, &replay, Event::Busy { tab: e.into(), req: lointain::jars::MOVE_REQ_BASE + 2, busy: false });
    });
    assert_eq!(rt.state.b.tab(e).map(|t| t.space), Some(work), "moved from its menu");
    untouched(&rt, &sent, "a background tab moved from its menu");

    rt.state.close(d);
    answer(&mut rt, &replay, 1, "typing");
    assert!(rt.state.link_preview.is_some(), "closing another tab leaves the preview");
    let sent = sent_by(&mut rt, &replay, undo);
    assert!(sent.iter().any(|c| matches!(c, Command::PromoteTab { to, .. } if *to == d.into())), "its page is back: {sent:?}");
    untouched(&rt, &sent, "a background tab closed and brought back");
}

/// A link preview belongs to the page it was opened from: moved to another Space, by a drag or
/// from its menu, that page takes the preview with it, and the keys go to the page then in view.
/// Undo brings the page back with no preview to lose.
#[test]
fn moving_the_page_under_a_link_preview_away_closes_it() {
    for how in ["drag", "menu"] {
        let (mut rt, replay) = live();
        let b = open(&mut rt, "https://left-behind.example/");
        let a = open(&mut rt, "https://under-preview.example/");
        let work = rt.state.b.new_space_background("Work");
        deliver(&mut rt, &replay, Event::LinkPreview { from: a.into(), url: "https://preview.example/".into(), private: false });
        let lp = rt.state.link_preview.as_ref().expect("preview open").key;

        let sent = sent_by(&mut rt, &replay, |rt| {
            match how {
                "drag" => rt.state.drop_tab(a, lointain::drag::Spot::Space(work)),
                _ => rt.state.move_tab_to_space_by_id(a, work),
            }
            deliver(rt, &replay, Event::Busy { tab: a.into(), req: lointain::jars::MOVE_REQ_BASE + 1, busy: false });
        });
        assert_eq!(rt.state.b.tab(a).map(|t| t.space), Some(work), "{how}: moved");
        assert!(rt.state.link_preview.is_none() && sent.contains(&Command::CloseTab(lp)), "{how}: no preview over another page: {sent:?}");
        let keys = sent.iter().rev().find(|c| matches!(c, Command::FocusPage(_) | Command::FocusUi));
        assert_eq!(keys, Some(&Command::FocusPage(b.into())), "{how}: the page now in view has the keys: {sent:?}");

        let sent = sent_by(&mut rt, &replay, undo);
        assert_ne!(rt.state.b.tab(a).map(|t| t.space), Some(work), "{how}: moved back");
        assert!(rt.state.link_preview.is_none() && !sent.contains(&Command::CloseTab(lp)), "{how}: nothing left to close: {sent:?}");
    }
}

/// A Space brought back by ⇧⌘T closes a preview left over the Space on screen, also when none of
/// its pages was kept.
#[test]
fn a_space_coming_back_closes_the_link_preview() {
    let (mut rt, replay) = live();
    let a = open(&mut rt, "https://under-preview.example/");
    let home = rt.state.b.active_space;
    let work = rt.state.b.new_space_background("Work");
    rt.state.switch_space(work);
    open(&mut rt, "https://in-work.example/");
    rt.state.switch_space(home);
    rt.state.archive_space(work);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Busy { tab: PageKey::Held(HeldPage(1)), req: 1, busy: false });
    assert!(rt.state.b.space(work).is_none() && rt.state.held.is_empty(), "let go, and no page kept");
    deliver(&mut rt, &replay, Event::LinkPreview { from: a.into(), url: "https://preview.example/".into(), private: false });
    let lp = rt.state.link_preview.as_ref().expect("preview open").key;

    let sent = sent_by(&mut rt, &replay, |rt| rt.state.reopen());
    assert!(rt.state.link_preview.is_none(), "another Space is in view");
    assert_ne!(rt.state.b.active_space, home, "its Space is back and on screen");
    let closed = sent.iter().position(|x| x == &Command::CloseTab(lp));
    let made = sent.iter().position(|x| matches!(x, Command::CreateTab { url, .. } if url == "https://in-work.example/"));
    assert!(closed.is_some() && made.is_some() && closed < made, "closed before the Space's page is made: {sent:?}");
}

/// An Undo that puts another page in view closes the preview before that page is made and takes
/// the keys, also when no kept page comes back.
#[test]
fn an_undo_that_changes_the_view_closes_the_link_preview_first() {
    let (mut rt, replay) = live();
    let a = open(&mut rt, "https://under-preview.example/");
    let c = open(&mut rt, "https://plain-closed.example/");
    rt.state.close(c);
    deliver(&mut rt, &replay, Event::Busy { tab: PageKey::Held(HeldPage(1)), req: 1, busy: false });
    assert!(rt.state.held.is_empty(), "nothing typed, so nothing is kept");
    assert_eq!(rt.state.b.current().active, Some(a));
    deliver(&mut rt, &replay, Event::LinkPreview { from: a.into(), url: "https://preview.example/".into(), private: false });
    let lp = rt.state.link_preview.as_ref().expect("preview open").key;

    let sent = sent_by(&mut rt, &replay, undo);
    assert!(rt.state.link_preview.is_none(), "another page is in view");
    assert_eq!(rt.state.b.current().active, Some(c));
    let at = |want: &dyn Fn(&Command) -> bool| sent.iter().position(want);
    let closed = at(&|x| x == &Command::CloseTab(lp));
    let made = at(&|x| matches!(x, Command::CreateTab { tab, .. } if *tab == c.into()));
    let keys = at(&|x| x == &Command::FocusPage(c.into()));
    assert!(closed.is_some() && closed < made && made < keys, "close, make, keys: {sent:?}");
}

/// A split keeps a link preview while the page it came from is one of its two: a page dropped
/// beside it, and an Undo that brings the other half back, leave the preview with the keys. A page
/// dropped onto that page's own half takes the preview with it.
#[test]
fn a_split_keeps_a_link_preview_while_its_page_stays_in_view() {
    use lointain_core::Side;
    let (mut rt, replay) = live();
    let other = open(&mut rt, "https://dropped-later.example/");
    let beside = open(&mut rt, "https://beside.example/draft");
    let source = open(&mut rt, "https://under-preview.example/");
    deliver(&mut rt, &replay, Event::LinkPreview { from: source.into(), url: "https://preview.example/".into(), private: false });
    let lp = rt.state.link_preview.as_ref().expect("preview open").key;
    let keys = |sent: &[Command]| sent.iter().rev().find(|c| matches!(c, Command::FocusPage(_) | Command::FocusUi)).cloned();
    let stays = |rt: &Runtime<State>, sent: &[Command], what: &str| {
        assert_eq!(rt.state.link_preview.as_ref().map(|p| p.key), Some(lp), "{what}: the preview stays");
        assert_eq!(keys(sent), Some(Command::FocusPage(lp)), "{what}: it has the keys: {sent:?}");
    };

    let sent = sent_by(&mut rt, &replay, |rt| rt.state.drop_beside(beside, Side::Right));
    stays(&rt, &sent, "a page dropped beside");

    rt.state.close(beside);
    answer(&mut rt, &replay, 1, "typing");
    let sent = sent_by(&mut rt, &replay, undo);
    assert!(sent.iter().any(|c| matches!(c, Command::PromoteTab { to, .. } if *to == beside.into())), "its page is back: {sent:?}");
    stays(&rt, &sent, "the other half closed and brought back");

    let sent = sent_by(&mut rt, &replay, |rt| rt.state.drop_beside(other, Side::Left));
    assert!(rt.state.link_preview.is_none() && sent.contains(&Command::CloseTab(lp)), "its page left the view: {sent:?}");
    assert_eq!(keys(&sent), Some(Command::FocusPage(other.into())), "the page dropped there has the keys: {sent:?}");
}
