use super::*;

// ---- each space's cookie jar (jars.rs) -----------------------------------------------------
//
// The first run's spaces: Personal has jar 0 (the original profile), Work jar 1. Chromium's side
// (two jars keep separate cookies, a dropped jar comes back empty) is space-jars.jsonl.

/// "Sign out of every site in this space" from the bar asks first. Sign out gives Personal a new,
/// empty jar (2: jar numbers are never reused), makes its page on screen again in it, and drops
/// the old jar's cookies. Work keeps its jar.
#[test]
fn signing_a_space_out_reopens_its_page_in_a_fresh_jar() {
    let home = format!("http://{HOME}");
    let steps = with(started(3, HOME), &[
        Command::ClosePopover,
        Command::FocusPage(3),
        // The confirmation takes the keys from the page.
        Command::FocusUi,
        Command::CloseTab(3),
        Command::CreateTab { tab: 3, url: home.clone(), jar: 2 },
        Command::FocusPage(3),
        Command::DropJar(0),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME]));
    settle(&mut rt);
    run_from_bar(&mut rt, "sign out of every site");
    assert!(matches!(rt.state.confirm, Some(lointain::confirm::SpaceConfirm::SignOut { .. })), "it asks first");
    assert!(texts(&rt).iter().any(|t| t == "Sign out of every site in Personal?"), "{:?}", texts(&rt));
    click_label(&mut rt, "Sign out");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().jar, lointain_core::JarId(2));
    assert_eq!(rt.state.b.spaces[1].jar, lointain_core::JarId(1), "Work keeps its logins");
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Signed out of every site in Personal"), "{:?}", texts_in(&rt, "notice"));
    played_to_the_end(&replay, "sign-out");
}

/// Cancel signs nothing out: no jar changes and Chromium hears only the keys going back.
#[test]
fn cancelling_the_sign_out_changes_nothing() {
    let steps = with(started(3, HOME), &[Command::ClosePopover, Command::FocusPage(3), Command::FocusUi, Command::FocusPage(3)]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME]));
    settle(&mut rt);
    run_from_bar(&mut rt, "sign out of every site");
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
    played_to_the_end(&replay, "delete-archived-jar");
}

/// A link previewed from a Work page opens in Work's jar, so it is signed in as Work is; opened
/// as a tab in Work it keeps its live page.
#[test]
fn a_link_preview_opens_in_its_spaces_jar() {
    let key = lointain_engine::LINK_PREVIEW_BASE;
    let next = format!("http://{NEXT}");
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        // Work's page on screen, in Work's jar.
        Step::Sent(Command::CreateTab { tab: 3, url: format!("http://{HOME}"), jar: 1 }),
        Step::Sent(Command::CreateTab { tab: key, url: next.clone(), jar: 1 }),
        Step::Sent(Command::FocusPage(key)),
        Step::Sent(Command::PromoteTab { from: key, to: 4 }),
        Step::Sent(Command::FocusPage(4)),
    ];
    let in_work = |s: &mut State| {
        let work = s.b.spaces[1].id;
        s.b.new_tab(work, &format!("http://{HOME}")).unwrap();
        s.b.switch_space(work).unwrap();
    };
    let (mut rt, replay) = app_with(steps, World::default(), in_work);
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::LinkPreview { from: 3, url: next, private: false });
    assert_eq!(rt.state.link_preview.as_ref().map(|p| p.jar), Some(1));
    rt.update(|s, tx| {
        s.promote_link_preview(tx);
    });
    assert!(rt.state.b.tab(TabId(4)).is_some(), "promoted into tab 4");
    assert_eq!(rt.state.page_jars.get(&TabId(4)), Some(&Some(lointain_core::JarId(1))));
    played_to_the_end(&replay, "preview-jar");
}

/// A preview that lands in a space with another jar (its space was signed out meanwhile) is not
/// promoted live: its page closes and the tab opens its address in the space's own jar.
#[test]
fn a_preview_promoted_into_another_jar_opens_afresh() {
    let key = lointain_engine::LINK_PREVIEW_BASE;
    let next = format!("http://{NEXT}");
    let steps = with(started(3, HOME), &[
        Command::CreateTab { tab: key, url: next.clone(), jar: 0 },
        Command::FocusPage(key),
        Command::CloseTab(3),
        Command::CreateTab { tab: 3, url: format!("http://{HOME}"), jar: 2 },
        Command::FocusPage(3),
        Command::DropJar(0),
        Command::CloseTab(key),
        Command::CreateTab { tab: 4, url: next.clone(), jar: 2 },
        Command::FocusPage(4),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME]));
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::LinkPreview { from: 3, url: next, private: false });
    let personal = rt.state.b.active_space;
    rt.update(move |s, _| {
        s.clear_space_logins(personal);
    });
    rt.update(|s, tx| {
        s.promote_link_preview(tx);
    });
    assert!(rt.state.b.tab(TabId(4)).is_some(), "promoted into tab 4");
    played_to_the_end(&replay, "preview-other-jar");
}
