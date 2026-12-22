use super::*;
use lointain::drag::UndoKind;
use lointain_core::{Section, SpaceId};
use lointain_engine::HELD_BASE;

// ---- closed pages kept behind Undo (`held.rs`) ---------------------------------------------------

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
/// says "typing" when a move asks). Closed again and left alone, it goes when Undo's time is up.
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
    assert!(rt.state.held.tabs().is_empty(), "and the page went with it");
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

/// A page that never answers (its own dialog holds it) is kept, and goes when Undo goes: another
/// notice, a dismissed toast, a change no Undo survives.
#[test]
fn a_kept_page_goes_when_its_undo_does() {
    let ends: [(&str, fn(&mut Runtime<State>)); 3] = [
        ("another notice", |rt| rt.state.notify("Copied")),
        ("dismissed", |rt| {
            rt.state.dismiss_toast();
        }),
        ("private browsing opened", |rt| rt.state.open_private()),
    ];
    for (what, end) in ends {
        let (mut rt, replay) = live();
        let t = open(&mut rt, "https://a.example/");
        rt.state.close(t);
        settle(&mut rt);
        assert_eq!(rt.state.held.tabs(), vec![t]);
        let sent = sent_by(&mut rt, &replay, end);
        assert!(sent.contains(&let_go(1)), "{what}: {sent:?}");
        assert!(rt.state.held.tabs().is_empty());
    }
}

/// Closing one tab after another: the last close is the one Undo brings back, so the page of the
/// one before goes when its Undo is replaced.
#[test]
fn a_second_close_lets_the_first_page_go() {
    let (mut rt, replay) = live();
    let (a, b) = (open(&mut rt, "https://a.example/"), open(&mut rt, "https://b.example/"));
    rt.state.close(b);
    answer(&mut rt, &replay, 1, "typing");
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.close(a));
    assert_eq!(sent, [hold(a.0, 2), let_go(1)]);
    answer(&mut rt, &replay, 2, "typing");
    let sent = sent_by(&mut rt, &replay, undo);
    assert!(sent.contains(&back(2, a)), "{sent:?}");
    assert!(rt.state.b.tab(b).is_none());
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
            "archive" => rt.state.archive_folder(fid),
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
/// when the row was opened again meanwhile (that newer page gives way).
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
        }
        let sent = sent_by(&mut rt, &replay, undo);
        assert!(sent.contains(&back(1, t)), "{sent:?}");
        assert_eq!(sent.contains(&Command::CloseTab(t.0)), reopened, "{sent:?}");
        // Chromium's word that the newer page closed does not close the tab.
        if reopened {
            deliver(&mut rt, &replay, Event::Closed(t.0));
        }
        assert_eq!(rt.state.b.tab(t).map(|t| (t.url.as_str(), t.open)), Some(("https://a.example/draft", true)));
    }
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
    rt.state.open_private();
    let (a, b) = (open(&mut rt, "https://a.example/"), open(&mut rt, "https://b.example/"));
    rt.state.close(b);
    answer(&mut rt, &replay, 1, "typing");
    let sent = sent_by(&mut rt, &replay, undo);
    assert!(sent.contains(&back(1, b)), "Undo works inside: {sent:?}");
    rt.state.close(b);
    answer(&mut rt, &replay, 2, "typing");
    let sent = sent_by(&mut rt, &replay, |rt| rt.state.end_private());
    let at = |c: &Command| sent.iter().position(|s| s == c).unwrap_or_else(|| panic!("{c:?} in {sent:?}"));
    assert!(at(&let_go(2)) < at(&Command::EndPrivate) && at(&Command::CloseTab(a.0)) < at(&Command::EndPrivate));
    assert!(rt.state.held.tabs().is_empty() && rt.state.undo.is_none());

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
    assert!(sent.contains(&let_go(1)), "the page has nothing left to wait for: {sent:?}");
}
