use lointain_core::TabId;
use lointain_engine::PageKey;
use lointain_engine::tab_page;
use super::*;

// ---- each space's cookie jar (jars.rs) -----------------------------------------------------
//
// The first run's spaces: Personal has jar 0 (the original profile), Work jar 1. Chromium's side
// (two jars keep separate cookies, a dropped jar comes back empty) is space-jars.jsonl.

/// The tab of tests below that work in Work: one page (tab 3) in Work, on screen.
fn in_work(s: &mut State) {
    let work = s.b.spaces[1].id;
    s.b.new_tab(work, &format!("http://{HOME}")).unwrap();
    s.b.switch_space(work).unwrap();
}

/// Work's page on screen, made at Ready in Work's jar (1).
fn started_in_work() -> Vec<Step> {
    vec![Step::Got(Event::Ready), Step::Sent(Command::SetColorScheme(None)), Step::Sent(Command::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 1 })]
}

/// "Reset this Space's logins and site data" from the bar asks first. Reset gives Work a new,
/// empty jar (2: jar numbers are never reused), makes its page on screen again in it, and drops
/// the old jar. Personal keeps the original profile.
#[test]
fn resetting_a_space_reopens_its_page_in_a_fresh_jar() {
    let home = format!("http://{HOME}");
    let steps = with(started_in_work(), &[
        Command::ClosePopover,
        Command::FocusPage(tab_page(3)),
        // The confirmation takes the keys from the page.
        Command::FocusUi,
        Command::CloseTab(tab_page(3)),
        Command::CreateTab { tab: tab_page(3), url: home.clone(), jar: 2 },
        Command::FocusPage(tab_page(3)),
        Command::DropJar(1),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), in_work);
    settle(&mut rt);
    run_from_bar(&mut rt, "reset this space");
    assert!(matches!(rt.state.confirm, Some(lointain::confirm::SpaceConfirm::SignOut { .. })), "it asks first");
    assert!(texts(&rt).iter().any(|t| t == "Reset Work\u{2019}s logins and site data?"), "{:?}", texts(&rt));
    let hosts = replay.borrow().host.len();
    assert!(texts(&rt).iter().any(|t| t.contains("extensions added in this Space")));
    click_label(&mut rt, "Reset Work");
    settle(&mut rt);
    // The page made again is a new, hidden window: it is put on screen, though its place is the same.
    let shown: Vec<Host> = replay.borrow().host[hosts..].iter().filter(|h| matches!(h, Host::Show(Some(PageKey::Tab(TabId(3))), ..))).cloned().collect();
    assert_eq!(shown.len(), 1, "the new page is shown: {:?}", &replay.borrow().host[hosts..]);
    assert_eq!(rt.state.b.current().jar, lointain_core::JarId(2));
    assert_eq!(rt.state.b.spaces[0].jar, lointain_core::JarId::ORIGINAL, "Personal keeps its logins");
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Reset Work: signed out of every site"), "{:?}", texts_in(&rt, "notice"));
    played_to_the_end(&replay, "reset");
}

/// Personal holds the original profile, where the Web Store's extensions live: a reset keeps it
/// there. Its cookies go at once and its page reloads, signed out; the rest of its site data,
/// passwords and autofill go at the next start (`wipe_original`), and the dialog says so.
#[test]
fn resetting_the_original_profiles_space_empties_it_in_place() {
    let steps = with(started(3, HOME), &[Command::ClosePopover, Command::FocusPage(tab_page(3)), Command::FocusUi, Command::DropJar(0), Command::Reload(tab_page(3))]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME]));
    settle(&mut rt);
    run_from_bar(&mut rt, "reset this space");
    assert!(texts(&rt).iter().any(|t| t.contains("Some sites may keep you signed in")));
    assert!(texts(&rt).iter().any(|t| t == "Next time Lointain starts"));
    assert!(texts(&rt).iter().any(|t| t.contains("including anything you save between now and then")));
    click_label(&mut rt, "Reset Personal");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().jar, lointain_core::JarId::ORIGINAL, "still the original profile");
    assert!(rt.state.b.wipe_original, "emptied at the next start");
    // The original profile is not let go: its folder and the cookies of later sign-ins stay;
    // the wipe of its passwords and autofill is recorded in jars.json before anything acts.
    let map = lointain::jars::read_jar_map(&rt.state.dir.join("Profile"));
    assert!(map.dropped.is_empty() && map.wipe_original, "{map:?}");
    played_to_the_end(&replay, "reset-original");
}

/// Cancel signs nothing out: no jar changes and Chromium hears only the keys going back.
#[test]
fn cancelling_the_sign_out_changes_nothing() {
    let steps = with(started(3, HOME), &[Command::ClosePopover, Command::FocusPage(tab_page(3)), Command::FocusUi, Command::FocusPage(tab_page(3))]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME]));
    settle(&mut rt);
    run_from_bar(&mut rt, "reset this space");
    click_label(&mut rt, "Cancel");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().jar, lointain_core::JarId::ORIGINAL);
    played_to_the_end(&replay, "sign-out-cancel");
}

/// An archived space keeps its jar (restoring it keeps its logins); deleting the archive for good
/// drops it.
#[test]
fn deleting_an_archived_space_drops_its_jar() {
    let steps = with(started(3, HOME), &[Command::DropJar(1)]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME]));
    settle(&mut rt);
    let work = rt.state.b.spaces[1].id;
    rt.update(move |s, _| s.archive_space(work));
    assert_eq!(rt.state.b.archived[0].jar, lointain_core::JarId(1), "archived with its jar");
    let aid = rt.state.b.archived[0].id;
    rt.update(move |s, _| {
        s.delete_archived_space(aid);
    });
    settle(&mut rt);
    // Recorded as let go in jars.json (findings 2 and 4 of the review of e42fc20): only a jar
    // recorded so is ever deleted, and the record comes before Chromium drops it.
    let map = lointain::jars::read_jar_map(&rt.state.dir.join("Profile"));
    assert_eq!(map.dropped, vec![1], "{map:?}");
    played_to_the_end(&replay, "delete-archived-jar");
}

/// A link previewed from a Work page opens in Work's jar, so it is signed in as Work is; opened
/// as a tab in Work it keeps its live page.
#[test]
fn a_link_preview_opens_in_its_spaces_jar() {
    let key = lointain_engine::PageKey::Preview(0);
    let next = format!("http://{NEXT}");
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        // Work's page on screen, in Work's jar.
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 1 }),
        Step::Sent(Command::CreateTab { tab: key, url: next.clone(), jar: 1 }),
        Step::Sent(Command::FocusPage(key)),
        Step::Sent(Command::PromoteTab { from: key, to: tab_page(4) }),
        Step::Sent(Command::FocusPage(tab_page(4))),
    ];
    let in_work = |s: &mut State| {
        let work = s.b.spaces[1].id;
        s.b.new_tab(work, &format!("http://{HOME}")).unwrap();
        s.b.switch_space(work).unwrap();
    };
    let (mut rt, replay) = app_with(steps, World::default(), in_work);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::LinkPreview { from: tab_page(3), url: next, private: false });
    deliver(&mut rt, &replay, Event::Loading { tab: key, loading: false, back: false, forward: false, secure: true });
    assert_eq!(rt.state.link_preview.as_ref().map(|p| p.jar), Some(1));
    rt.update(|s, tx| {
        s.promote_link_preview(tx);
    });
    assert!(rt.state.b.tab(TabId(4)).is_some(), "promoted into tab 4");
    assert_eq!(rt.state.pages.jar(TabId(4)), Some(Some(lointain_core::JarId(1))));
    assert_eq!(rt.state.pages.secure(TabId(4)), Some(true), "matching-jar promoted preview must keep its secure lock");
    played_to_the_end(&replay, "preview-jar");
}

/// A preview that lands in a space with another jar (its space was reset meanwhile) is not
/// promoted live: its page closes and the tab opens its address in the space's own jar.
#[test]
fn a_preview_promoted_into_another_jar_opens_afresh() {
    let key = lointain_engine::PageKey::Preview(0);
    let next = format!("http://{NEXT}");
    let steps = with(started_in_work(), &[
        Command::CreateTab { tab: key, url: next.clone(), jar: 1 },
        Command::FocusPage(key),
        Command::CloseTab(tab_page(3)),
        Command::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 2 },
        Command::FocusPage(tab_page(3)),
        Command::DropJar(1),
        Command::CloseTab(key),
        Command::CreateTab { tab: tab_page(4), url: next.clone(), jar: 2 },
        Command::FocusPage(tab_page(4)),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), in_work);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::LinkPreview { from: tab_page(3), url: next, private: false });
    let work = rt.state.b.active_space;
    rt.update(move |s, _| {
        s.clear_space_logins(work);
    });
    rt.update(|s, tx| {
        s.promote_link_preview(tx);
    });
    assert!(rt.state.b.tab(TabId(4)).is_some(), "promoted into tab 4");
    played_to_the_end(&replay, "preview-other-jar");
}

/// A whole folder moved to Work (a drop on Work's dot) takes its tabs there: its live page from
/// Personal's jar is let go at once (no Work row runs on Personal's logins), the note names
/// Work's logins, and Work shows the page made again in its own jar.
#[test]
fn a_folder_moved_to_another_space_shows_its_pages_in_that_spaces_jar() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        // Personal's page on screen: tab 4, in the folder.
        Step::Sent(Command::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }),
        // The folder leaves: its page from Personal's jar goes at once, and Personal shows tab 3.
        // It asks the page first: not busy, so it moves at once.
        Step::Sent(Command::AskBusy { tab: tab_page(4), req: lointain::jars::MOVE_REQ_BASE + 1 }),
        Step::Got(Event::Busy { tab: tab_page(4), req: lointain::jars::MOVE_REQ_BASE + 1, busy: false }),
        Step::Sent(Command::CloseTab(tab_page(4))),
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        Step::Sent(Command::FocusPage(tab_page(3))),
        // Work shows tab 4: its page opens in Work's jar.
        Step::Sent(Command::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 1 }),
        Step::Sent(Command::FocusPage(tab_page(4))),
    ];
    let foldered = |s: &mut State| {
        session(&[HOME, NEXT])(s);
        let sp = s.b.active_space;
        s.b.create_folder(sp, "Trip", lointain_core::Section::Regular, &[TabId(4)]).unwrap();
        s.b.select_tab(TabId(4)).unwrap();
    };
    let (mut rt, replay) = app_with(steps, World::default(), foldered);
    settle(&mut rt);
    let fid = rt.state.b.current().folders[0].id;
    let work = rt.state.b.spaces[1].id;
    rt.update(move |s, _| s.drop_folder(fid, lointain::drag::Spot::Space(work)));
    settle(&mut rt);
    assert_eq!(rt.state.b.tab(TabId(4)).unwrap().space, work);
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Moved to Work \u{b7} reloaded with Work\u{2019}s logins"), "{:?}", texts_in(&rt, "notice"));
    click_label(&mut rt, "Space Work");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    assert_eq!(rt.state.pages.jar(TabId(4)), Some(Some(lointain_core::JarId(1))));
    played_to_the_end(&replay, "folder-jar");
}

/// A move between Spaces asks the page first. Busy (here, playing), it asks the person: "Move
/// and reload …? It's playing media; it will reload with Work's logins." with Cancel first.
/// Cancel moves nothing; Move and reload moves it and reloads it in Work's jar.
#[test]
fn a_busy_page_asks_before_a_move_reloads_it() {
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    for confirm in [false, true] {
        let mut steps = with(started(5, THIRD), &[Command::ClosePopover, Command::FocusPage(tab_page(5)), Command::AskBusy { tab: tab_page(5), req }]);
        steps.push(Step::Got(Event::BusyReason { tab: tab_page(5), req, why: "playing".into() }));
        steps.push(Step::Got(Event::Busy { tab: tab_page(5), req, busy: true }));
        // The question takes the keys; Cancel gives them back to the page.
        steps.push(Step::Sent(Command::FocusUi));
        let steps = if confirm {
            with(steps, &[Command::CloseTab(tab_page(5)), Command::CreateTab { tab: tab_page(4), url: format!("http://{NEXT}"), jar: 0 }, Command::FocusPage(tab_page(4))])
        } else {
            with(steps, &[Command::FocusPage(tab_page(5))])
        };
        let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
        settle(&mut rt);
        rt.update(|s, _| s.b.tab_mut(TabId(5)).unwrap().title = "Night drive".into());
        run_from_bar(&mut rt, "move tab to work");
        assert!(matches!(rt.state.confirm, Some(lointain::confirm::SpaceConfirm::MoveBusy { .. })), "it asks first");
        let all = texts(&rt);
        assert!(all.iter().any(|t| t == "Move and reload Night drive?"), "{all:?}");
        assert!(all.iter().any(|t| t == "It\u{2019}s playing media; it will reload with Work\u{2019}s logins."), "{all:?}");
        let work = lointain_core::SpaceId(2);
        if confirm {
            click_label(&mut rt, "Move and reload");
            settle(&mut rt);
            assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, work, "moved");
        } else {
            click_label(&mut rt, "Cancel");
            settle(&mut rt);
            assert_ne!(rt.state.b.tab(TabId(5)).unwrap().space, work, "Cancel moves nothing");
        }
        played_to_the_end(&replay, if confirm { "busy-move-confirm" } else { "busy-move-cancel" });
    }
}

/// A page that does not answer (a dialog holds it) is not moved behind its back: after a moment
/// the person is asked, as for a busy one.
#[test]
fn a_page_that_does_not_answer_is_asked_about() {
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    let steps = with(started(5, THIRD), &[Command::ClosePopover, Command::FocusPage(tab_page(5)), Command::AskBusy { tab: tab_page(5), req }, Command::FocusUi]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    run_from_bar(&mut rt, "move tab to work");
    assert!(rt.state.confirm.is_none(), "it waits for the answer");
    for _ in 0..(60.0 * (lointain::jars::MOVE_ANSWER_SECS + 0.5)) as usize {
        rt.frame(1.0 / 60.0);
    }
    assert!(texts(&rt).iter().any(|t| t.starts_with("It\u{2019}s not answering")), "{:?}", texts(&rt));
    played_to_the_end(&replay, "busy-move-silent");
}

/// A sign-in page in Work, for a site Personal holds cookies for: a quiet note says so, and
/// "Open there" opens the page in Personal. Only the presence of cookies is asked; nothing
/// crosses jars.
#[test]
fn a_sign_in_page_says_where_you_are_signed_in() {
    let login = "https://github.com/login".to_string();
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: login.clone(), jar: 1 }),
        Step::Sent(Command::CookiesElsewhere { tab: tab_page(3), url: login.clone(), jars: vec![0], req }),
        Step::Got(Event::CookiesElsewhere { tab: tab_page(3), req, jars: vec![0] }),
        // "Open there": Personal, a new tab in its jar.
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreateTab { tab: tab_page(4), url: login.clone(), jar: 0 }),
        Step::Sent(Command::FocusPage(tab_page(4))),
    ];
    let in_work_login = |s: &mut State| {
        let work = s.b.spaces[1].id;
        s.b.new_tab(work, "https://github.com/login").unwrap();
        s.b.switch_space(work).unwrap();
    };
    let (mut rt, replay) = app_with(steps, World::default(), in_work_login);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Loaded(tab_page(3)));
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "You may be signed in to github.com in Personal"), "{:?}", texts_in(&rt, "notice"));
    click_key(&mut rt, "toast-action");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().name, "Personal");
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.url.as_str()), Some("https://github.com/login"));
    // A page that loads again does not ask twice.
    deliver(&mut rt, &replay, Event::Loaded(tab_page(3)));
    played_to_the_end(&replay, "sign-in-hint");
}

/// An ordinary page asks nothing; neither does a sign-in page in private browsing.
#[test]
fn only_a_normal_sign_in_page_asks_about_other_spaces() {
    let (mut rt, replay) = app_with(started(3, HOME), World::default(), session(&[HOME]));
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Loaded(tab_page(3)));
    rt.update(|s, _| {
        let (p, _) = s.b.open_private("Private");
        let t = s.b.new_tab(p, "https://github.com/login").unwrap();
        s.ask_signed_in_elsewhere(t);
    });
    assert!(rt.state.pages.hint_questions_empty(), "private browsing never asks");
    played_to_the_end(&replay, "no-hint");
}

/// No other Space holds the site's cookies: no note. An answer to another question (a stale
/// request number) shows nothing either.
#[test]
fn no_note_without_cookies_elsewhere_or_for_a_stale_answer() {
    let login = "https://github.com/login".to_string();
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: login.clone(), jar: 1 }),
        Step::Sent(Command::CookiesElsewhere { tab: tab_page(3), url: login.clone(), jars: vec![0], req }),
    ];
    let in_work_login = |s: &mut State| {
        let work = s.b.spaces[1].id;
        s.b.new_tab(work, "https://github.com/login").unwrap();
        s.b.switch_space(work).unwrap();
    };
    let (mut rt, replay) = app_with(steps, World::default(), in_work_login);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Loaded(tab_page(3)));
    deliver(&mut rt, &replay, Event::CookiesElsewhere { tab: tab_page(3), req: req + 7, jars: vec![0] });
    assert!(texts_in(&rt, "notice").is_empty(), "a stale answer shows nothing: {:?}", texts_in(&rt, "notice"));
    deliver(&mut rt, &replay, Event::CookiesElsewhere { tab: tab_page(3), req, jars: vec![] });
    assert!(texts_in(&rt, "notice").is_empty(), "no cookies elsewhere, no note: {:?}", texts_in(&rt, "notice"));
    played_to_the_end(&replay, "no-hint-elsewhere");
}

/// Every way to move a tab between Spaces asks its page first and moves only on the answer:
/// the tab menu's Move to Space, a selection's Move to, and a folder's Move to Space.
#[test]
fn every_move_entry_point_asks_the_page_first() {
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    for way in ["tab menu", "selection", "folder menu"] {
        let steps = with(started(5, THIRD), &[Command::AskBusy { tab: tab_page(5), req }]);
        let tweak = move |s: &mut State| {
            three_tabs()(s);
            if way == "folder menu" {
                let sp = s.b.active_space;
                s.b.create_folder(sp, "Trip", lointain_core::Section::Regular, &[TabId(5)]).unwrap();
                s.b.select_tab(TabId(5)).unwrap();
            }
        };
        let (mut rt, replay) = app_with(steps, World::default(), tweak);
        settle(&mut rt);
        let work = rt.state.b.spaces[1].id;
        rt.update(move |s, _| match way {
            "tab menu" => s.move_tab_to_space_by_id(TabId(5), work),
            "selection" => {
                s.tab_selection.tabs = [TabId(4), TabId(5)].into_iter().collect();
                s.tab_selection.space = Some(s.b.active_space);
                s.move_selected_tabs_to_space(work);
            }
            _ => {
                let fid = s.b.current().folders[0].id;
                s.move_folder_to_space(fid, work);
            }
        });
        settle(&mut rt);
        assert!(replay.borrow().sent.contains(&Command::AskBusy { tab: tab_page(5), req }), "{way}: asks the page");
        assert_ne!(rt.state.b.tab(TabId(5)).unwrap().space, work, "{way}: waits for the answer");
        deliver(&mut rt, &replay, Event::Busy { tab: tab_page(5), req, busy: false });
        assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, work, "{way}: not busy, so it moves");
    }
}

/// The wait for a silent page wakes the loop by itself: nothing else has to happen for the
/// question to come up after MOVE_ANSWER_SECS.
#[test]
fn the_wait_for_a_silent_page_arms_a_wake() {
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    let steps = with(started(5, THIRD), &[Command::AskBusy { tab: tab_page(5), req }]);
    let (mut rt, _replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    for _ in 0..600 {
        rt.frame(1.0 / 60.0);
    }
    let work = rt.state.b.spaces[1].id;
    rt.update(move |s, _| s.drop_tab(TabId(5), lointain::drag::Spot::Space(work)));
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
    let at = rt.clock;
    let wake = rt.wake_deadline().expect("a wake is armed for the end of the wait");
    assert!(wake > at && wake <= at + lointain::jars::MOVE_ANSWER_SECS + 0.1, "wake {wake} at {at}");
}

/// A move whose tab closes, or whose destination goes, while its page is asked, asks nothing
/// afterwards; a second move that needs no question still moves at once.
#[test]
fn a_waiting_move_lets_go_of_what_is_gone_and_does_not_block_others() {
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    for what in ["tab closed", "space archived", "second move"] {
        let steps = with(started(5, THIRD), &[Command::AskBusy { tab: tab_page(5), req }]);
        let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
        settle(&mut rt);
        let work = rt.state.b.spaces[1].id;
        rt.update(move |s, _| s.drop_tab(TabId(5), lointain::drag::Spot::Space(work)));
        settle(&mut rt);
        match what {
            "tab closed" => rt.update(|s, _| s.close(TabId(5))),
            "space archived" => rt.update(move |s, _| s.archive_space(work)),
            _ => {
                // Tab 4 has no page to ask about, but moves keep their order (review of 9fc7708,
                // finding 4): it waits its turn, and is not lost.
                rt.update(move |s, _| s.drop_tab(TabId(4), lointain::drag::Spot::Space(work)));
                settle(&mut rt);
                assert_ne!(rt.state.b.tab(TabId(4)).unwrap().space, work, "it does not overtake the first");
                deliver(&mut rt, &replay, Event::Busy { tab: tab_page(5), req, busy: false });
                assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, work, "the first moves");
                // Tab 4 is Personal's page on screen now: its turn comes, and it is asked first.
                assert!(rt.state.queued_moves.is_empty() && rt.state.pending_move.as_ref().is_some_and(|p| p.req == req + 1));
                deliver(&mut rt, &replay, Event::Busy { tab: tab_page(4), req: req + 1, busy: false });
                assert_eq!(rt.state.b.tab(TabId(4)).unwrap().space, work, "then the second, not lost");
                continue;
            }
        }
        for _ in 0..(60.0 * (lointain::jars::MOVE_ANSWER_SECS + 0.5)) as usize {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.state.confirm.is_none(), "{what}: nothing left to ask about");
        assert!(rt.state.pending_move.is_none(), "{what}");
        let _ = replay;
    }
}

/// Enter right after the question shows presses Cancel (focused first): the tab stays.
#[test]
fn enter_on_the_busy_question_cancels() {
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    let mut steps = with(started(5, THIRD), &[Command::ClosePopover, Command::FocusPage(tab_page(5)), Command::AskBusy { tab: tab_page(5), req }]);
    steps.push(Step::Got(Event::BusyReason { tab: tab_page(5), req, why: "typing".into() }));
    steps.push(Step::Got(Event::Busy { tab: tab_page(5), req, busy: true }));
    let (mut rt, _replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    run_from_bar(&mut rt, "move tab to work");
    assert!(texts(&rt).iter().any(|t| t.starts_with("It\u{2019}s holding text you typed")), "{:?}", texts(&rt));
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.confirm.is_none());
    assert_ne!(rt.state.b.tab(TabId(5)).unwrap().space, lointain_core::SpaceId(2), "Enter is Cancel");
}

/// A sign-in page that loaded out of view is asked about again at its next load, when on
/// screen; two sign-in pages loading together each keep their own question.
#[test]
fn a_sign_in_page_out_of_view_is_asked_again() {
    let tweak = |s: &mut State| {
        let work = s.b.spaces[1].id;
        s.b.new_tab(work, "https://gitlab.com/users/sign_in").unwrap();
        s.b.new_tab(work, "https://github.com/login").unwrap();
        s.b.switch_space(work).unwrap();
    };
    let (mut rt, replay) = app_with(vec![Step::Got(Event::Ready)], World::default(), tweak);
    settle(&mut rt);
    let active = rt.state.b.current().active.unwrap().0;
    let other = if active == 3 { 4 } else { 3 };
    rt.update(|s, _| {
        s.pages.attach_live(TabId(other), s.b.tab_jar(TabId(other)));
    });
    // The page on screen first: the later question must not replace its own.
    replay.borrow_mut().deliver(Event::Loaded(tab_page(active)));
    replay.borrow_mut().deliver(Event::Loaded(tab_page(other)));
    settle(&mut rt);
    let asked = |replay: &RefCell<Replay>, tab: u64| replay.borrow().sent.iter().filter_map(|c| if let Command::CookiesElsewhere { tab: t, req, .. } = c { (*t == tab_page(tab)).then_some(*req) } else { None }).collect::<Vec<_>>();
    let (q_other, q_active) = (asked(&replay, other), asked(&replay, active));
    assert_eq!((q_other.len(), q_active.len()), (1, 1), "both asked");
    deliver(&mut rt, &replay, Event::CookiesElsewhere { tab: tab_page(other), req: q_other[0], jars: vec![0] });
    assert!(texts_in(&rt, "notice").is_empty(), "out of view: no note");
    deliver(&mut rt, &replay, Event::CookiesElsewhere { tab: tab_page(active), req: q_active[0], jars: vec![0] });
    assert!(texts_in(&rt, "notice").iter().any(|t| t.starts_with("You may be signed in to")), "the page on screen keeps its own question: {:?}", texts_in(&rt, "notice"));
    rt.update(move |s, _| s.select(TabId(other)));
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Loaded(tab_page(other)));
    assert_eq!(asked(&replay, other).len(), 2, "asked again at its next load, on screen");
}

/// Quitting writes every profile's cookies to disk first: the process ends right after the quit
/// hook, and Chromium writes cookies only every half minute (seen live: a Work cookie set just
/// before quit was gone at the next start).
#[test]
fn quitting_writes_every_jars_cookies() {
    let (mut rt, replay) = app_with(started_in_work(), World::default(), in_work);
    settle(&mut rt);
    assert_eq!(replay.borrow().cookies_flushed, 0, "not before quit");
    rt.update(|s, tx| lointain::on_quit(s, tx));
    assert_eq!(replay.borrow().cookies_flushed, 1, "once, at quit");
    played_to_the_end(&replay, "quit-flush");
}

/// Finding 9 (review of e42fc20): a second move made while the first waits on its busy question
/// is not dropped: it waits its turn, asks its own page once the first settles, and moves.
#[test]
fn a_move_made_while_another_waits_runs_after_it() {
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    let both_open = |s: &mut State| {
        three_tabs()(s);
        // Tab 4's page is open too (in Personal's jar), so its move asks first as well.
        s.pages.attach_live(TabId(4), Some(lointain_core::JarId::ORIGINAL));
    };
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::AskBusy { tab: tab_page(5), req }]), World::default(), both_open);
    settle(&mut rt);
    let work = rt.state.b.spaces[1].id;
    rt.update(move |s, _| s.drop_tab(TabId(5), lointain::drag::Spot::Space(work)));
    settle(&mut rt);
    rt.update(move |s, _| s.drop_tab(TabId(4), lointain::drag::Spot::Space(work)));
    settle(&mut rt);
    assert_eq!(rt.state.queued_moves.len(), 1, "the second move waits its turn");
    assert_ne!(rt.state.b.tab(TabId(4)).unwrap().space, work);
    deliver(&mut rt, &replay, Event::Busy { tab: tab_page(5), req, busy: false });
    assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, work, "the first moves");
    let asked = replay.borrow().sent.iter().any(|c| matches!(c, Command::AskBusy { tab: PageKey::Tab(TabId(4)), req: r } if *r == req + 1));
    assert!(asked, "then the second asks its page: {:?}", replay.borrow().sent);
    deliver(&mut rt, &replay, Event::Busy { tab: tab_page(4), req: req + 1, busy: false });
    assert_eq!(rt.state.b.tab(TabId(4)).unwrap().space, work, "and moves");
    assert!(rt.state.queued_moves.is_empty() && rt.state.pending_move.is_none());
}

/// Review of 9fc7708, finding 1: jars.json follows every save of the session, so a lost session
/// finds each space's jar by its name as it is now. Work renamed Bank and a new Work made: the
/// map names Bank's jar 1 and the new Work's jar 2, and a lost session gives Work jar 2.
#[test]
fn every_save_keeps_jars_json_up_to_date() {
    let (mut rt, replay) = app_with(started(3, HOME), World::default(), session(&[HOME]));
    settle(&mut rt);
    rt.update(|s, _| {
        // A save first (as every session has had), then the rename and the new space.
        s.dirty = true;
        s.save_session();
        let work = s.b.spaces[1].id;
        s.b.rename_space(work, "Bank").unwrap();
        s.b.new_space("Work");
        s.dirty = true;
        s.save_session();
    });
    let map = lointain::jars::read_jar_map(&rt.state.dir.join("Profile"));
    assert_eq!(map.spaces, vec![("Personal".to_string(), 0), ("Bank".to_string(), 1), ("Work".to_string(), 2)]);
    let mut lost = lointain_core::Browser::first_run(&["Personal".into(), "Work".into()]);
    lost.adopt_jar_map(&map, &[1, 2]);
    assert_eq!(lost.spaces[1].jar, lointain_core::JarId(2), "the new Work, never Bank's logins");
    played_to_the_end(&replay, "jars-follow-saves");
}

/// Review of 9fc7708, findings 3 and 4: a held move replays what was asked when it was made, not
/// the selection or the Space on screen when the answer comes; a move made meanwhile waits its
/// turn, and when the answer comes behind an open confirmation, it runs once that closes.
#[test]
fn a_held_move_replays_what_was_asked_and_the_queue_drains_after_a_confirm() {
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::AskBusy { tab: tab_page(5), req }]), World::default(), three_tabs());
    settle(&mut rt);
    let (personal, work) = (rt.state.b.spaces[0].id, rt.state.b.spaces[1].id);
    // Tabs 4 and 5 selected and moved to Work: tab 5's page is asked about.
    rt.update(move |s, _| {
        s.tab_selection.tabs = [TabId(4), TabId(5)].into_iter().collect();
        s.tab_selection.space = Some(personal);
        s.move_selected_tabs_to_space(work);
    });
    settle(&mut rt);
    assert!(rt.state.pending_move.is_some());
    // Meanwhile: the selection changes to tab 3 alone, and tab 3 is sent to Work from its menu
    // (it waits its turn); a confirmation opens (an archive of Work).
    rt.update(move |s, tx| {
        s.tab_selection.tabs = [TabId(3)].into_iter().collect();
        s.move_tab_to_space_by_id(TabId(3), work);
        s.open_archive_space_popup(work, None, tx);
    });
    let space_of = |rt: &rune::Runtime<State>, t: u64| rt.state.b.tab(TabId(t)).unwrap().space;
    assert_eq!(space_of(&rt, 3), personal, "tab 3 waits its turn");
    deliver(&mut rt, &replay, Event::Busy { tab: tab_page(5), req, busy: false });
    assert_eq!((space_of(&rt, 4), space_of(&rt, 5)), (work, work), "the tabs selected when asked moved");
    assert_eq!(space_of(&rt, 3), personal, "tab 3 still waits: a confirmation is open");
    rt.update(|s, tx| {
        s.cancel_confirm(tx);
    });
    settle(&mut rt);
    // Its turn: tab 3 is Personal's page on screen now, so it is asked first.
    let r = rt
        .state
        .pending_move
        .as_ref()
        .map(|p| p.req)
        .expect("tab 3 must become pending_move and ask busy after confirmation closes");
    deliver(&mut rt, &replay, Event::Busy { tab: tab_page(3), req: r, busy: false });
    assert_eq!(space_of(&rt, 3), work, "the confirmation closed: the queue drains");
    assert!(rt.state.queued_moves.is_empty());
}

/// Finding 3: a drop in a Space's list, held for its question while another Space comes on
/// screen, lands in the Space it was made in.
#[test]
fn a_held_drop_lands_in_the_space_it_was_made_in() {
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::AskBusy { tab: tab_page(5), req }]), World::default(), three_tabs());
    settle(&mut rt);
    let work = rt.state.b.spaces[1].id;
    // Work on screen, tab 5 (Personal) dropped into Work's list.
    rt.update(move |s, _| {
        let _ = s.b.switch_space(work);
        s.drop_tab(TabId(5), lointain::drag::Spot::Gap { pinned: false, gap: 0 });
    });
    settle(&mut rt);
    assert!(rt.state.pending_move.is_some(), "asked first");
    // Personal comes back on screen before the answer.
    let personal = rt.state.b.spaces[0].id;
    rt.update(move |s, _| {
        let _ = s.b.switch_space(personal);
    });
    deliver(&mut rt, &replay, Event::Busy { tab: tab_page(5), req, busy: false });
    assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, work, "it lands in Work, where it was dropped");
}

/// Review of 9fc7708, finding 6: kept logins (a jar no Space uses) can be forgotten. From the
/// bar, "Forget unused logins…" asks first; Forget records the jar as let go in jars.json (its
/// folder goes at the next start) and drops its cookies now.
#[test]
fn unused_logins_can_be_forgotten_from_the_bar() {
    let kept = |s: &mut State| {
        session(&[HOME])(s);
        s.jar_map.kept = vec![("Side".into(), 4)];
    };
    let (mut rt, replay) = app_with(started(3, HOME), World::default(), kept);
    settle(&mut rt);
    run_from_bar(&mut rt, "forget unused logins");
    assert!(matches!(rt.state.confirm, Some(lointain::confirm::SpaceConfirm::ForgetJars { .. })), "it asks first");
    assert!(texts(&rt).iter().any(|t| t == "Forget the logins Side used?"), "{:?}", texts(&rt));
    click_label(&mut rt, "Forget");
    settle(&mut rt);
    let map = lointain::jars::read_jar_map(&rt.state.dir.join("Profile"));
    assert_eq!((map.dropped.clone(), map.kept.clone()), (vec![4], vec![]), "{map:?}");
    assert!(replay.borrow().sent.contains(&Command::DropJar(4)));
    assert!(!replay.borrow().sent.iter().any(|c| matches!(c, Command::DropJar(j) if *j != 4)), "no other jar");
}

/// Targeted review of 78a4d93, finding 2: while the busy question's confirmation is open, a new
/// move waits behind the held one: it neither runs first nor replaces the confirmation, and both
/// run, in order, once it is answered.
#[test]
fn a_move_made_while_the_busy_question_is_open_waits_behind_it() {
    let req = lointain::jars::MOVE_REQ_BASE + 1;
    let mut steps = with(started(5, THIRD), &[Command::AskBusy { tab: tab_page(5), req }]);
    steps.push(Step::Got(Event::Busy { tab: tab_page(5), req, busy: true }));
    let (mut rt, _replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    let work = rt.state.b.spaces[1].id;
    rt.update(move |s, _| s.drop_tab(TabId(5), lointain::drag::Spot::Space(work)));
    settle(&mut rt);
    assert!(matches!(rt.state.confirm, Some(lointain::confirm::SpaceConfirm::MoveBusy { .. })), "busy: it asks");
    // Tab 4 (no page) sent to Work while the question is up.
    rt.update(move |s, _| s.move_tab_to_space_by_id(TabId(4), work));
    settle(&mut rt);
    assert_ne!(rt.state.b.tab(TabId(4)).unwrap().space, work, "it does not run before the held move");
    assert!(matches!(rt.state.confirm, Some(lointain::confirm::SpaceConfirm::MoveBusy { .. })), "nor replace its question");
    rt.update(|s, tx| {
        s.accept_confirm(tx);
    });
    settle(&mut rt);
    assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, work, "the held move runs");
    let r = rt
        .state
        .pending_move
        .as_ref()
        .map(|p| p.req)
        .expect("tab 4 must become pending_move and ask busy after held move completes");
    // Tab 4 became Personal's page on screen: its own turn asks it first.
    deliver(&mut rt, &_replay, Event::Busy { tab: tab_page(4), req: r, busy: false });
    assert_eq!(rt.state.b.tab(TabId(4)).unwrap().space, work, "then the one made meanwhile");
}

/// Promoting a standalone `QuickPreview` into a Space whose cookie jar differs from the jar it
/// was opened in (e.g., opened while Personal/jar 0 was active, then user switched to Work/jar 1)
/// closes the preview page and creates a fresh tab in Work's jar instead of promoting across jars.
#[test]
fn quick_preview_promoted_into_space_with_different_jar_closes_preview_and_opens_afresh() {
    let key = lointain_engine::PageKey::Preview(0);
    let ext_url = format!("http://{NEXT}");
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: format!("http://{HOME}"), jar: 0 }),
        // External URL opens while Personal (jar 0) is active.
        Step::Sent(Command::CreateTab { tab: key, url: ext_url.clone(), jar: 0 }),
        Step::Sent(Command::FocusPage(key)),
        Step::Sent(Command::Activate),
        // User switches main window to Work (jar 1, empty -> FocusUi).
        Step::Sent(Command::FocusUi),
        // Promoting into Work (jar 1 != preview jar 0) closes preview and creates fresh in jar 1.
        Step::Sent(Command::CloseTab(key)),
        Step::Sent(Command::CreateTab { tab: tab_page(4), url: ext_url.clone(), jar: 1 }),
        Step::Sent(Command::FocusPage(tab_page(4))),
        Step::Sent(Command::Activate),
    ];
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME]));
    settle(&mut rt);

    deliver(&mut rt, &replay, Event::OpenUrl(ext_url));
    deliver(&mut rt, &replay, Event::Loading { tab: key, loading: false, back: false, forward: false, secure: true });
    assert_eq!(rt.state.quick_preview.as_ref().map(|q| q.jar), Some(0));

    let work = rt.state.b.spaces[1].id;
    rt.update(move |s, _| s.switch_space(work));
    settle(&mut rt);

    rt.update(|s, tx| {
        assert_eq!(s.promote_quick_preview(tx), Some(TabId(4)));
    });
    settle(&mut rt);
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.space), Some(work));
    assert_eq!(rt.state.pages.jar(TabId(4)), Some(Some(lointain_core::JarId(1))));
    assert_eq!(rt.state.pages.secure(TabId(4)), None, "mismatched-jar fresh page must not inherit preview's secure flag");
    played_to_the_end(&replay, "quick-preview-jar-mismatch");
}

/// `rehome_pages()` closes every live page whose tab's Space jar no longer matches `pages.jar`,
/// immediately recreates ONLY the ones currently in view (active tab + its split partner) in the
/// new jar, and leaves background moved tabs asleep until selected. `ensure_engine_tab()` also
/// defensively rehomes a tab whose `pages.jar` disagrees with its Space jar.
#[test]
fn rehome_pages_recreates_only_in_view_and_split_pages_while_background_tabs_stay_asleep() {
    let (mut rt, replay) = app_with(vec![Step::Got(Event::Ready)], World::default(), |_| {});
    settle(&mut rt);
    let work = rt.state.b.spaces[1].id;
    let work_jar = rt.state.b.space_jar(work).unwrap();
    rt.state.switch_space(work);

    let a = rt.state.open_new_tab("https://a.example/").unwrap();
    let b = rt.state.open_new_tab("https://b.example/").unwrap();
    let bg = rt.state.open_new_tab("https://bg.example/").unwrap();
    let defensive = rt.state.open_new_tab("https://defensive.example/").unwrap();
    settle(&mut rt);
    rt.state.b.split(a, b, lointain_core::Side::Right).unwrap();
    rt.state.b.select_tab(a).unwrap();
    settle(&mut rt);

    // Simulate all four tabs still holding stale jar-0 pages while living in Work (jar 1).
    for id in [a, b, bg, defensive] {
        rt.state.pages.attach_live(id, Some(lointain_core::JarId::ORIGINAL));
    }

    // 1. Test `ensure_engine_tab` defensive jar-mismatch path on `defensive` first.
    let from = replay.borrow().sent.len();
    rt.state.ensure_engine_tab(defensive);
    let def_sent = replay.borrow().sent[from..].to_vec();
    assert_eq!(
        def_sent,
        vec![
            Command::CloseTab(defensive.into()),
            Command::CreateTab { tab: defensive.into(), url: "https://defensive.example/".into(), jar: work_jar.0 },
        ],
        "ensure_engine_tab must close stale-jar page and recreate in tab's jar"
    );
    assert_eq!(rt.state.pages.jar(defensive), Some(Some(work_jar)));

    // 2. Test `rehome_pages()` with split pair (a, b) in view and `bg` out of view.
    let from = replay.borrow().sent.len();
    let count = rt.state.rehome_pages();
    let sent = replay.borrow().sent[from..].to_vec();
    assert_eq!(count, 3, "a, b, and bg all had stale jar 0");

    // All three stale jar-0 pages were closed.
    for id in [a, b, bg] {
        assert!(sent.contains(&Command::CloseTab(id.into())), "stale page {id:?} must close: {sent:?}");
    }
    // Active tab `a` and split partner `b` were recreated immediately in Work's jar 1.
    for (id, url) in [(a, "https://a.example/"), (b, "https://b.example/")] {
        assert!(sent.contains(&Command::CreateTab { tab: id.into(), url: url.into(), jar: work_jar.0 }), "in-view {id:?} recreated: {sent:?}");
        assert!(rt.state.pages.is_live(id));
        assert_eq!(rt.state.pages.jar(id), Some(Some(work_jar)));
    }
    // Background tab `bg` was NOT recreated eagerly — it stays asleep until selected.
    assert!(!sent.iter().any(|c| matches!(c, Command::CreateTab { tab, .. } if *tab == bg.into())), "background tab stays asleep: {sent:?}");
    assert!(!rt.state.pages.is_live(bg) && rt.state.pages.jar(bg).is_none());
}

/// Resetting or deleting one Space's cookie jar closes ONLY that jar's live and held pages before
/// `Command::DropJar`, leaving another Space's live and held pages completely untouched.
#[test]
fn dropping_one_spaces_jar_spares_other_spaces_live_and_held_pages() {
    use lointain_engine::PageKey;
    let (mut rt, replay) = app_with(vec![Step::Got(Event::Ready)], World::default(), |_| {});
    settle(&mut rt);

    // Personal (jar 0): 1 live tab + 1 held page (PageKey::Held(HeldPage(1))).
    let p_live = rt.state.open_new_tab("https://personal-live.example/").unwrap();
    let p_held = rt.state.open_new_tab("https://personal-held.example/").unwrap();
    settle(&mut rt);
    rt.state.close(p_held);
    for s in busy_with(1, "typing") {
        let Step::Got(e) = s else { unreachable!() };
        deliver(&mut rt, &replay, e);
    }

    // Work (jar 1): 1 live tab + 1 held page (PageKey::Held(HeldPage(2))).
    let work = rt.state.b.spaces[1].id;
    let work_jar = rt.state.b.space_jar(work).unwrap();
    rt.state.switch_space(work);
    let w_live = rt.state.open_new_tab("https://work-live.example/").unwrap();
    let w_held = rt.state.open_new_tab("https://work-held.example/").unwrap();
    settle(&mut rt);
    rt.state.close(w_held);
    for s in busy_with(2, "typing") {
        let Step::Got(e) = s else { unreachable!() };
        deliver(&mut rt, &replay, e);
    }
    assert_eq!(rt.state.held.tabs(), vec![p_held, w_held]);

    // Reset Work's logins -> closes Work's live & held pages before DropJar(work_jar),
    // while Personal's live tab & held page stay completely untouched.
    let from = replay.borrow().sent.len();
    assert!(rt.state.clear_space_logins(work));
    settle(&mut rt);
    let sent = replay.borrow().sent[from..].to_vec();

    let pos = |cmd: &Command| sent.iter().position(|c| c == cmd).unwrap_or_else(|| panic!("{cmd:?} missing in {sent:?}"));
    let drop_idx = pos(&Command::DropJar(work_jar.0));
    assert!(pos(&Command::CloseTab(w_live.into())) < drop_idx, "Work live tab closes before DropJar: {sent:?}");
    assert!(pos(&Command::CloseTab(PageKey::Held(HeldPage(2)))) < drop_idx, "Work held page closes before DropJar: {sent:?}");
    assert!(!sent.contains(&Command::CloseTab(p_live.into())), "Personal live tab spared: {sent:?}");
    assert!(!sent.contains(&Command::CloseTab(PageKey::Held(HeldPage(1)))), "Personal held page spared: {sent:?}");
    assert!(rt.state.pages.is_live(p_live), "Personal live tab stays created");
    assert_eq!(rt.state.held.tabs(), vec![p_held], "Personal held page stays held");
}

/// Regression (PR A2 Pass 1): moving the tab currently searched by an open Find pill into a Space
/// with another cookie jar (which calls `rehome_pages` -> `sleep_live_page`)
/// must immediately clear stale `find.found` counts and trigger a fresh `Command::Find` on the
/// newly active tab — both on a direct move and after a delayed `AskBusy` move answer.
#[test]
fn moving_searched_tab_to_another_jar_clears_stale_find_count_and_searches_active_tab() {
    let (mut rt, replay) = app_with(vec![Step::Got(Event::Ready)], World::default(), |_| {});
    settle(&mut rt);
    let personal = rt.state.b.spaces[0].id;
    let work = rt.state.b.spaces[1].id;

    let stay = rt.state.open_new_tab("https://stay.example/").unwrap();
    let moved_delayed = rt.state.open_new_tab("https://moved-delayed.example/").unwrap();
    let moved_direct = rt.state.open_new_tab("https://moved-direct.example/").unwrap();
    settle(&mut rt);

    // 1. Delayed move: start moving `moved_delayed` to Work (asks AskBusy), open Find and get
    //    "3 of 5" while waiting, then answer not-busy so the move + `rehome_pages` runs.
    rt.state.select(moved_delayed);
    settle(&mut rt);
    rt.update(|s, _| {
        s.move_tab_to_space_by_id(moved_delayed, work);
    });
    settle(&mut rt);
    let req = replay
        .borrow()
        .sent
        .iter()
        .rev()
        .find_map(|c| match c {
            Command::AskBusy { tab, req } if *tab == moved_delayed.into() => Some(*req),
            _ => None,
        })
        .expect("AskBusy sent for delayed move");

    rt.update(|s, tx| {
        lointain::find::open(s, tx);
        s.bar.query = rune::TextEdit::new("needle");
    });
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Found { tab: moved_delayed.into(), count: 5, active: 3, last: true });
    assert_eq!(rt.state.find.tab, Some(moved_delayed));
    assert_eq!(rt.state.find.found, Some(lointain::find::Found { count: 5, active: 3 }));

    let from = replay.borrow().sent.len();
    deliver(&mut rt, &replay, Event::Busy { tab: moved_delayed.into(), req, busy: false });
    let sent = replay.borrow().sent[from..].to_vec();
    let now_active = rt.state.b.current().active.expect("neighbor active after move");
    assert_ne!(now_active, moved_delayed);
    assert_eq!(rt.state.b.active_space, personal);
    assert_eq!(rt.state.find.found, None, "stale match count from moved tab must clear immediately");
    assert_eq!(rt.state.find.tab, Some(now_active), "Find must bind to the newly active tab");
    assert!(
        sent.contains(&Command::Find { tab: now_active.into(), text: "needle".into(), forward: true, next: false }),
        "Find must immediately search the newly active tab after rehome_pages: {sent:?}"
    );

    // 2. Direct move (move_approved = true): Find has "2 of 4" on `moved_direct`, then moves it
    //    directly into Work; Find clears stale count and searches `stay`.
    rt.state.select(moved_direct);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Found { tab: moved_direct.into(), count: 4, active: 2, last: true });
    assert_eq!(rt.state.find.tab, Some(moved_direct));
    assert_eq!(rt.state.find.found, Some(lointain::find::Found { count: 4, active: 2 }));

    let from = replay.borrow().sent.len();
    rt.update(|s, _| {
        s.move_approved = true;
        s.move_tab_to_space_by_id(moved_direct, work);
    });
    settle(&mut rt);
    let sent = replay.borrow().sent[from..].to_vec();
    assert_eq!(rt.state.b.current().active, Some(stay));
    assert_eq!(rt.state.find.found, None, "stale match count from directly moved tab must clear");
    assert_eq!(rt.state.find.tab, Some(stay));
    assert!(
        sent.contains(&Command::Find { tab: stay.into(), text: "needle".into(), forward: true, next: false }),
        "Find must search the remaining active tab after direct cross-jar move: {sent:?}"
    );

    // 3. In-place jar reset (`clear_space_logins` -> `rehome_pages` recreates the active tab in a
    //    new jar while Find is open): clears stale `find.found` and immediately searches the
    //    newly recreated page.
    rt.state.switch_space(work);
    let work_tab = rt.state.open_new_tab("https://work-reset.example/").unwrap();
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Found { tab: work_tab.into(), count: 6, active: 1, last: true });
    assert_eq!(rt.state.find.tab, Some(work_tab));
    assert_eq!(rt.state.find.found, Some(lointain::find::Found { count: 6, active: 1 }));

    let from = replay.borrow().sent.len();
    assert!(rt.state.clear_space_logins(work));
    settle(&mut rt);
    let sent = replay.borrow().sent[from..].to_vec();
    assert_eq!(rt.state.b.current().active, Some(work_tab));
    assert_eq!(rt.state.find.found, None, "stale match count must clear when active tab rehomes in place");
    assert_eq!(rt.state.find.tab, Some(work_tab));
    assert!(
        sent.contains(&Command::Find { tab: work_tab.into(), text: "needle".into(), forward: true, next: false }),
        "Find must re-search the newly created page after clear_space_logins rehome: {sent:?}"
    );

    // 4. Page self-close (`Event::Closed` -> `close_for_good` -> `forget_tab`, bypassing
    //    `hold_or_close`) while Find is open must clear stale `find.found` and immediately search
    //    the surviving neighbor tab.
    let work_stay = rt.state.open_new_tab("https://work-stay.example/").unwrap();
    rt.state.select(work_tab);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Found { tab: work_tab.into(), count: 9, active: 4, last: true });
    assert_eq!(rt.state.find.tab, Some(work_tab));
    assert_eq!(rt.state.find.found, Some(lointain::find::Found { count: 9, active: 4 }));

    let from = replay.borrow().sent.len();
    deliver(&mut rt, &replay, Event::Closed(work_tab.into()));
    let sent = replay.borrow().sent[from..].to_vec();
    assert_eq!(rt.state.b.current().active, Some(work_stay));
    assert_eq!(rt.state.find.found, None, "Event::Closed via forget_tab must clear stale find.found");
    assert_eq!(rt.state.find.tab, Some(work_stay), "Find must bind to surviving neighbor tab");
    assert!(
        sent.contains(&Command::Find { tab: work_stay.into(), text: "needle".into(), forward: true, next: false }),
        "Event::Closed while Find is open must immediately search surviving neighbor tab: {sent:?}"
    );
}

/// Regression (PR A3): resetting a Space's logins (`clear_space_logins` -> `rehome_pages`) on a
/// visible tab with open tab-bound popovers (`site_info`, `zoom_popover`, `nav_history`,
/// `link_status`) detaches every stale popover from the old jar's page while recreating the tab in
/// its fresh jar, and clears any pending `sleep.snapping` on background tabs rehomed asleep.
#[test]
fn rehome_pages_detaches_stale_popovers_on_visible_rehomed_tab() {
    let (mut rt, replay) = app_with(vec![Step::Got(Event::Ready)], World::default(), |_| {});
    settle(&mut rt);
    let work = rt.state.b.spaces[1].id;
    rt.state.switch_space(work);
    let bg = rt.state.open_new_tab("https://work-bg.example/").unwrap();
    let vis = rt.state.open_new_tab("https://work-vis.example/").unwrap();
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Loading { tab: bg.into(), loading: false, back: false, forward: false, secure: true });
    deliver(&mut rt, &replay, Event::Loaded(bg.into()));
    deliver(&mut rt, &replay, Event::Loading { tab: vis.into(), loading: false, back: true, forward: false, secure: true });
    deliver(&mut rt, &replay, Event::Zoom { tab: vis.into(), percent: 125, can_in: true, can_out: true });

    // Start sleeping `bg` so it waits in `sleep.snapping`, and open all popovers on visible `vis`.
    let now = rt.clock();
    assert!(rt.state.sleep_tab(bg, now));
    assert!(rt.state.sleep.is_snapping(bg));
    rt.update(|s, tx| {
        s.open_zoom_popover(vis, false, tx);
        s.nav_history.seed_open(
            vis,
            lointain::nav_history::NavDirection::Back,
            [0.0, 0.0, 20.0, 20.0],
            false,
            vec![
                lointain_engine::NavHistoryEntry { id: 1, url: "https://work-vis.example/prev".into(), title: "Prev".into() },
                lointain_engine::NavHistoryEntry { id: 2, url: "https://work-vis.example/".into(), title: "Now".into() },
            ],
            1,
        );
        s.sync_nav_history_host();
        s.site_info = Some(lointain::site_info::SiteInfo {
            tab: vis,
            origin: "https://work-vis.example".into(),
            url: "https://work-vis.example/".into(),
            host: "work-vis.example".into(),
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
    // Set link_status right before clear_space_logins (after settle, since reconcile hides link
    // status while popovers are open) so we prove rehome_pages itself clears link_status synchronously.
    rt.state.link_status.active = Some(lointain::link_status::ActiveStatus {
        tab: vis,
        raw_url: "https://old-jar-hover.example/".into(),
        formatted: lointain_core::link_status::format_link_url("https://old-jar-hover.example/").unwrap(),
        dodge_right: false,
    });
    assert!(rt.state.site_info.is_some() && rt.state.zoom_popover.is_some() && rt.state.nav_history.open.is_some());
    assert!(rt.state.link_status.active.is_some());

    assert!(rt.state.clear_space_logins(work));
    // Check synchronous detachment immediately before settle too!
    assert!(rt.state.site_info.is_none(), "rehome must synchronously detach stale site_info");
    assert!(rt.state.zoom_popover.is_none(), "rehome must synchronously detach stale zoom_popover");
    assert!(rt.state.nav_history.open.is_none(), "rehome must synchronously detach stale nav_history");
    assert!(rt.state.link_status.active.is_none(), "rehome must synchronously detach stale link_status");
    settle(&mut rt);
    let new_jar = rt.state.b.space_jar(work).unwrap();
    assert_eq!(rt.state.pages.jar(vis), Some(Some(new_jar)), "visible tab recreated in new jar");
    assert!(!rt.state.pages.is_live(bg), "background tab stays asleep");
    assert!(!rt.state.sleep.is_snapping(bg), "rehome clears pending sleep snapshot on background tab");
    assert!(replay.borrow().host.contains(&Host::NavHistoryOpen(false)), "nav_history host synced closed on rehome");
}
