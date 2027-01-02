//! Sleeping tabs, driven headlessly against a replayed Chromium (`crates/app/src/sleep.rs`):
//! - a tab out of view for `[tabs] sleep_after` minutes (Rune's clock) is asked whether it is
//!   busy and, on "no", lets its page go and keeps its row, dimmed as a resting link is;
//! - the tab in view and its split partner never sleep; a tab opened in the background counts
//!   from when it opened; a split partner counts from when the split ended;
//! - a busy page, a silent page and a loading page stay awake and are looked at again after
//!   ten minutes (or one interval when that is shorter); a late answer puts nothing to sleep;
//! - private tabs never sleep and the private space offers none of it;
//! - "Put to sleep", "Wake tab" and "Sleep other tabs" from the tab menu, "Sleep other tabs"
//!   from the command bar; explicit sleep does not ask the page;
//! - waking by a click, by ⌃Tab, from the command bar and by a split makes the page again;
//! - Chromium's `Closed` for a slept page keeps the row and adds nothing to ⇧⌘T;
//! - the setting applies live from the command bar, Settings and config.toml; 0 = never;
//! - the Snapshot preview of a sleeping tab never wakes it and says "Asleep · last seen …";
//! - nothing reads as asleep in a browser with no Chromium, and a starting one does not flicker;
//! - idle frames, counting or all asleep, send nothing, place nothing and redraw nothing.

use lointain_engine::tab_page;
use std::cell::RefCell;
use std::rc::Rc;

use lointain::state::{BarMode, State};
use lointain_core::commands::{Action, Target};
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::{Browser, Side, TabId};
use lointain_engine::seam::{Command, Replay, Step, World};
use lointain_engine::Event;
use rune::{App, Color, ElementInfo, Env, Pixels, Runtime};

use crate::common::assert_state_invariants;

const HOME: &str = "http://127.0.0.1:47183/home.html";
const NEXT: &str = "http://127.0.0.1:47183/next.html";
const THIRD: &str = "http://127.0.0.1:47183/find.html";
const MIN: f64 = 60.0;

fn app_with(steps: Vec<Step>, tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    replay.borrow_mut().world = World::default();
    let dir = std::path::PathBuf::from("/nonexistent");
    let mut s = State::with(dir, Config::default(), Theme::default_theme(), Browser::new_profile(), vec![], engine);
    s.set_keymap(Default::default());
    s.bar_inline = true;
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    (rt, replay)
}

/// A restored session in the first space: these addresses as tabs 3, 4, ... with no page made
/// yet, the last one active.
fn session(urls: &[&str]) -> impl FnOnce(&mut State) {
    let urls: Vec<String> = urls.iter().map(|u| u.to_string()).collect();
    move |s: &mut State| {
        let space = s.b.active_space;
        for u in &urls {
            s.b.new_tab(space, u).unwrap();
        }
    }
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..6 {
        rt.frame(1.0 / 60.0);
    }
}

/// Lets `secs` pass on Rune's clock in one step, then a few frames for answers to arrive.
fn pass(rt: &mut Runtime<State>, secs: f64) {
    rt.frame(secs);
    settle(rt);
}

fn select(rt: &mut Runtime<State>, id: u64) {
    rt.update(|s, _| s.select(TabId(id)));
    settle(rt);
}

fn deliver(rt: &mut Runtime<State>, replay: &RefCell<Replay>, e: Event) {
    replay.borrow_mut().deliver(e);
    settle(rt);
}

/// A browser started on a restored session of `urls` (tabs 3..), Chromium ready (it answers
/// nothing by itself: tests deliver the answers), with a page made for every tab by selecting
/// each once, ending on the last. So every tab but the last is awake and out of view from now.
fn awake(urls: &[&str]) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (mut rt, replay) = app_with(vec![Step::Got(Event::Ready)], session(urls));
    settle(&mut rt);
    let last = 2 + urls.len() as u64;
    for id in 3..last {
        select(&mut rt, id);
    }
    select(&mut rt, last);
    for id in 3..=last {
        loaded(&mut rt, &replay, id);
    }
    assert_eq!(rt.state.pages.live_count(), urls.len(), "every tab has its page");
    // Every page already has a fresh Snapshot (as after a hover), so a tab sent to sleep goes
    // at once. The tests of the last Snapshot before sleep clear this first.
    rt.update(|s, _| {
        for id in 3..=last {
            let url = s.b.tab(TabId(id)).unwrap().url.clone();
            s.hover_preview.seed_thumbnail(TabId(id), url, Pixels::from_rgba(1, 1, vec![0; 4]), 4);
        }
    });
    (rt, replay)
}

/// Chromium says tab `id`'s page finished loading (a page still loading is never put to sleep).
fn loaded(rt: &mut Runtime<State>, replay: &RefCell<Replay>, id: u64) {
    deliver(rt, replay, Event::Loading { tab: tab_page(id), loading: false, back: false, forward: false, secure: false });
    assert!(!rt.state.b.tab(TabId(id)).unwrap().loading);
}

fn mark(replay: &RefCell<Replay>) -> usize {
    replay.borrow().sent.len()
}

/// What the app sent to Chromium since `mark`.
fn sent_since(replay: &RefCell<Replay>, mark: usize) -> Vec<Command> {
    replay.borrow().sent[mark..].to_vec()
}

fn element(rt: &Runtime<State>, key: &str) -> Option<ElementInfo> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn label_of(rt: &Runtime<State>, key: &str) -> String {
    element(rt, key).unwrap_or_else(|| panic!("missing element {key:?}")).label.unwrap_or_default()
}

/// The ink of a sidebar row's title.
fn title_ink(rt: &Runtime<State>, id: u64) -> Color {
    let all = rt.elements();
    let row = all.iter().find(|e| e.key.as_deref() == Some(&format!("tab-{id}")) && !e.exiting).unwrap_or_else(|| panic!("no row for tab {id}"));
    let [x, y, w, h] = row.rect;
    let inside = |r: [f32; 4]| r[0] >= x && r[1] >= y && r[0] + r[2] <= x + w + 0.5 && r[1] + r[3] <= y + h + 0.5;
    all.iter()
        .find(|e| !e.exiting && e.text.is_some() && inside(e.rect))
        .and_then(|e| e.text_color)
        .unwrap_or_else(|| panic!("tab {id}'s row has no title"))
}

fn texts(rt: &Runtime<State>) -> Vec<String> {
    rt.elements().into_iter().filter(|e| !e.exiting).filter_map(|e| e.text).collect()
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let r = element(rt, key).unwrap_or_else(|| panic!("missing element {key:?}")).rect;
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

/// Right-clicks a sidebar row: its menu opens.
fn open_menu(rt: &mut Runtime<State>, key: &str) {
    let r = element(rt, key).unwrap_or_else(|| panic!("missing element {key:?}")).rect;
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0);
    assert!(rt.state.tab_menu.is_some(), "the menu of {key} opened");
}

/// The open menu's rows, as (label, enabled, hint).
fn menu_rows(rt: &Runtime<State>) -> Vec<(String, bool, String)> {
    let menu = rt.state.tab_menu.as_ref().expect("a menu is open");
    let look = lointain::view::look(&rt.state);
    lointain::tab_menu::entries(&rt.state, &look, menu).into_iter().map(|e| (e.label, e.enabled, e.shortcut)).collect()
}

fn menu_row(rt: &Runtime<State>, label: &str) -> Option<(bool, String)> {
    menu_rows(rt).into_iter().find(|(l, _, _)| l == label).map(|(_, enabled, hint)| (enabled, hint))
}

/// Clicks the open menu's row with this label.
fn menu_click(rt: &mut Runtime<State>, label: &str) {
    let idx = menu_rows(rt).iter().position(|(l, _, _)| l == label).unwrap_or_else(|| panic!("the menu has no {label:?}: {:?}", menu_rows(rt)));
    click_key(rt, &format!("tab-menu-item-{idx}"));
}

fn redraws() -> u64 {
    lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws))
}

fn ask(tab: u64, req: u64) -> Command {
    Command::AskBusy { tab: tab_page(tab), req }
}

fn not_busy(tab: u64, req: u64) -> Event {
    Event::Busy { tab: tab_page(tab), req, busy: false }
}

fn asleep(rt: &Runtime<State>, id: u64) -> bool {
    rt.state.is_asleep(TabId(id))
}

// ---- automatic sleep ---------------------------------------------------------------------------

/// The whole flow against a scripted Chromium, command for command: a restored session, a tab
/// shown once and left, two hours out of view, the busy question, Chromium's "not busy", the
/// page closed, Chromium's `Closed` for it, and the page made again when its row is clicked.
#[test]
fn a_tab_out_of_view_sleeps_after_the_interval_and_wakes_on_a_click() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: tab_page(4), url: NEXT.into(), jar: 0 }),
        // Tab 3 shown once (its page is made), then back to tab 4.
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: HOME.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(tab_page(3))),
        // Its page loads (the test delivers that news), and its icon is fetched.
        Step::Sent(Command::FetchFavicon { tab: tab_page(3), url: "http://127.0.0.1:47183/favicon.ico".into() }),
        Step::Sent(Command::FocusPage(tab_page(4))),
        // Two hours later: asked, answered, put to sleep.
        Step::Sent(ask(3, 1)),
        Step::Got(not_busy(3, 1)),
        Step::Sent(Command::CloseTab(tab_page(3))),
        Step::Got(Event::Closed(tab_page(3))),
        // Its row clicked: the page is made again at its address and takes the keys.
        Step::Sent(Command::CreateTab { tab: tab_page(3), url: HOME.into(), jar: 0 }),
        Step::Sent(Command::FocusPage(tab_page(3))),
    ];
    let (mut rt, replay) = app_with(steps, |s| {
        session(&[HOME, NEXT])(s);
        // A closed kept link (tab 5), to compare the dimming with.
        let space = s.b.active_space;
        s.b.add_kept_link(space, "http://127.0.0.1:47183/kept.html", "Kept link", None, None).unwrap();
    });
    settle(&mut rt);
    assert!(asleep(&rt, 3), "a restored tab not shown yet is asleep");
    assert_eq!(label_of(&rt, "tab-3"), format!("{}, asleep", rt.state.b.tab(TabId(3)).unwrap().label()));
    select(&mut rt, 3);
    loaded(&mut rt, &replay, 3);
    replay.borrow_mut().deliver(Event::Title(tab_page(3), "Home page".into()));
    replay.borrow_mut().deliver(Event::FaviconRgba(tab_page(3), 1, 1, vec![10, 20, 30, 255]));
    select(&mut rt, 4);
    let left = rt.state.sleep.away_since(TabId(3)).expect("tab 3 counts from when it left view");
    assert_eq!(rt.state.sleep.away_since(TabId(4)), None, "the tab in view counts nothing");
    assert_eq!(rt.state.sleep.next_deadline(), Some(left + 120.0 * MIN));
    assert!(!asleep(&rt, 3));
    assert_eq!(label_of(&rt, "tab-3"), "Home page");
    let (awake_ink, resting_ink) = (title_ink(&rt, 3), title_ink(&rt, 5));
    assert_ne!(awake_ink, resting_ink);
    // Its page already has a fresh Snapshot (as after a hover): it will sleep with no capture.
    rt.update(|s, _| s.hover_preview.seed_thumbnail(TabId(3), HOME, Pixels::from_rgba(1, 1, vec![0; 4]), 4));

    // One minute short of two hours: nothing is asked.
    let before = mark(&replay);
    pass(&mut rt, 119.0 * MIN - 1.0);
    assert_eq!(sent_since(&replay, before), vec![]);
    assert!(!asleep(&rt, 3));

    // Two hours: asked, and on "not busy" the page is closed. The row stays, dimmed exactly as
    // the resting link is, and says it is asleep. Title and icon stay; ⇧⌘T gains nothing.
    pass(&mut rt, 2.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![ask(3, 1), Command::CloseTab(tab_page(3))]);
    assert!(asleep(&rt, 3));
    assert!(!rt.state.pages.is_live(TabId(3)));
    let tab = rt.state.b.tab(TabId(3)).expect("the tab is still there");
    assert!(tab.open, "asleep is open with no page, not closed");
    assert_eq!(tab.title, "Home page");
    assert_eq!(tab.url, HOME);
    assert!(rt.state.favicons.contains_key(&TabId(3)), "the icon stays");
    assert!(rt.state.closed.is_empty(), "sleep is not a closed tab: ⇧⌘T has nothing to reopen");
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4)]);
    assert_eq!(label_of(&rt, "tab-3"), "Home page, asleep");
    assert_eq!(title_ink(&rt, 3), resting_ink, "a sleeping row's title is the resting link's muted ink");
    assert_eq!(rt.state.sleep.next_deadline(), None, "nothing left to fall due");
    assert_eq!(rt.state.sleep.last_seen(TabId(3)), Some(left));
    assert!(!rt.state.dirty || rt.state.saver.is_none());

    // A click wakes it: the page is made again and the row reads as before.
    click_key(&mut rt, "tab-3");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    assert!(!asleep(&rt, 3));
    assert_eq!(label_of(&rt, "tab-3"), "Home page");
    assert_ne!(title_ink(&rt, 3), resting_ink);
    let r = replay.borrow();
    assert!(r.mismatches.is_empty(), "the app went off script: {:#?}\nsent: {:#?}", r.mismatches, r.sent);
    assert!(r.finished(), "the script was not played to its end; next expected: {:?}", r.expected());
}

/// In view is the active tab and its split partner: neither is ever asked. The partner starts
/// counting when the split ends, not before.
#[test]
fn the_tab_in_view_and_its_split_partner_never_sleep() {
    let (mut rt, replay) = awake(&[HOME, NEXT, THIRD]);
    rt.update(|s, _| s.split_with(TabId(4), Side::Right));
    settle(&mut rt);
    assert_eq!(lointain::sleep::in_view(&rt.state).iter().flatten().count(), 2);
    assert!(lointain::sleep::in_view(&rt.state).contains(&Some(TabId(4))) && lointain::sleep::in_view(&rt.state).contains(&Some(TabId(5))));
    assert_eq!(rt.state.sleep.away_since(TabId(4)), None);
    assert_eq!(rt.state.sleep.away_since(TabId(5)), None);

    let before = mark(&replay);
    pass(&mut rt, 121.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![ask(3, 1)], "only the tab out of view is asked");
    deliver(&mut rt, &replay, not_busy(3, 1));
    assert!(asleep(&rt, 3));

    // Ten more hours: the two pages on screen are never asked and never close.
    let before = mark(&replay);
    pass(&mut rt, 600.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![]);
    assert!(rt.state.pages.is_live(TabId(4)) && rt.state.pages.is_live(TabId(5)));

    // The split ends: the page that left the screen counts from now.
    rt.update(|s, _| s.end_split());
    settle(&mut rt);
    let active = rt.state.b.current().active.unwrap().0;
    let partner = if active == 4 { 5 } else { 4 };
    let left = rt.state.sleep.away_since(TabId(partner)).expect("the partner counts from the split's end");
    assert!((left - rt.state.sleep.now()).abs() < 1.0);
    let before = mark(&replay);
    pass(&mut rt, 119.0 * MIN);
    assert!(!sent_since(&replay, before).iter().any(|c| matches!(c, Command::AskBusy { .. })));
    pass(&mut rt, 2.0 * MIN);
    assert_eq!(sent_since(&replay, before).iter().filter(|c| matches!(c, Command::AskBusy { .. })).collect::<Vec<_>>(), vec![&ask(partner, 2)]);
}

/// A tab opened in the background (a link opened in a new tab) counts from when it opened.
#[test]
fn a_tab_opened_in_the_background_counts_from_when_it_opened() {
    let (mut rt, replay) = awake(&[HOME]);
    pass(&mut rt, 50.0 * MIN);
    deliver(&mut rt, &replay, Event::OpenTab { from: tab_page(3), url: NEXT.into(), foreground: false, private: false });
    assert_eq!(rt.state.b.current().active, Some(TabId(3)), "it opened behind");
    assert!(rt.state.pages.is_live(TabId(4)));
    let opened = rt.state.sleep.away_since(TabId(4)).expect("it counts at once");
    assert!((opened - 50.0 * MIN).abs() < 2.0, "from when it opened: {opened}");
    loaded(&mut rt, &replay, 4);
    let before = mark(&replay);
    pass(&mut rt, 119.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![]);
    pass(&mut rt, 1.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![ask(4, 1)]);
}

/// A busy page stays awake and is asked again ten minutes later; so is a page that never
/// answers (a dialog holds it). An answer to an earlier question changes nothing. Coming back
/// to the tab forgets the question.
#[test]
fn a_busy_or_silent_page_stays_awake_and_is_asked_again() {
    let (mut rt, replay) = awake(&[HOME, NEXT]);
    let before = mark(&replay);
    pass(&mut rt, 120.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![ask(3, 1)]);
    deliver(&mut rt, &replay, Event::Busy { tab: tab_page(3), req: 1, busy: true });
    assert!(!asleep(&rt, 3), "a busy page stays awake");
    assert_eq!(sent_since(&replay, before), vec![ask(3, 1)], "and its page stays open");

    // Not before ten minutes, then again.
    pass(&mut rt, 9.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![ask(3, 1)]);
    pass(&mut rt, 1.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![ask(3, 1), ask(3, 2)]);

    // No answer at all (a dialog is open): awake, and asked again after ten more minutes.
    pass(&mut rt, 10.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![ask(3, 1), ask(3, 2), ask(3, 3)]);
    assert!(!asleep(&rt, 3));

    // The dialog is dismissed and the old question is answered at last: it is not the latest
    // question, so nothing sleeps on it. A repeated answer to an answered question neither.
    deliver(&mut rt, &replay, not_busy(3, 2));
    deliver(&mut rt, &replay, not_busy(3, 1));
    assert!(!asleep(&rt, 3));
    assert_eq!(sent_since(&replay, before).len(), 3);

    // The tab is looked at while its question is out: the answer, coming once it is out of
    // view again, puts nothing to sleep (it has not been away two hours any more).
    select(&mut rt, 3);
    select(&mut rt, 4);
    deliver(&mut rt, &replay, not_busy(3, 3));
    assert!(!asleep(&rt, 3));
    assert!(!sent_since(&replay, before).contains(&Command::CloseTab(tab_page(3))));

    // Two more hours away, the latest question answered "not busy": asleep.
    let before = mark(&replay);
    pass(&mut rt, 120.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![ask(3, 4)]);
    deliver(&mut rt, &replay, not_busy(3, 4));
    assert!(asleep(&rt, 3));
    assert_eq!(sent_since(&replay, before), vec![ask(3, 4), Command::CloseTab(tab_page(3))]);
}

/// The app asks to be woken at the earliest deadline, once: a browser left alone (one long step
/// of the clock, no frame of its own in between) asks the page at the deadline itself and again
/// every ten minutes while it does not answer, not whenever a frame happens to come.
#[test]
fn the_rules_wake_at_their_deadlines_by_themselves() {
    let (mut rt, replay) = awake(&[HOME, NEXT]);
    let left = rt.state.sleep.away_since(TabId(3)).unwrap();
    let before = mark(&replay);
    rt.frame(495.0 * MIN);
    let asks: Vec<Command> = sent_since(&replay, before).into_iter().filter(|c| matches!(c, Command::AskBusy { .. })).collect();
    // At 120 minutes, then every 10 until 495: 120, 130, ..., 490.
    assert_eq!(asks, (1..=38).map(|req| ask(3, req)).collect::<Vec<_>>());
    assert_eq!(rt.state.sleep.next_deadline(), Some(left + 120.0 * MIN + 38.0 * 10.0 * MIN));
    assert!(!asleep(&rt, 3), "no answer, no sleep");
}

/// A page still loading is not asked; it is looked at again later, and asked once loaded.
#[test]
fn a_loading_page_is_left_alone_until_it_has_loaded() {
    let (mut rt, replay) = awake(&[HOME, NEXT]);
    deliver(&mut rt, &replay, Event::Loading { tab: tab_page(3), loading: true, back: false, forward: false, secure: false });
    assert!(rt.state.b.tab(TabId(3)).unwrap().loading);
    let before = mark(&replay);
    pass(&mut rt, 121.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![], "a loading page is not asked");
    rt.update(|s, _| s.b.tab_mut(TabId(3)).unwrap().loading = false);
    pass(&mut rt, 10.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![ask(3, 1)]);
    // It starts loading again before it answers: the answer does not put it to sleep.
    rt.update(|s, _| s.b.tab_mut(TabId(3)).unwrap().loading = true);
    deliver(&mut rt, &replay, not_busy(3, 1));
    assert!(!asleep(&rt, 3));
}

/// Private tabs never sleep, whatever the clock says, and the private space offers no sleep:
/// no menu rows, no command, and the explicit calls refuse. Normal tabs behind it still do.
#[test]
fn private_tabs_never_sleep() {
    let (mut rt, replay) = awake(&[HOME]);
    rt.update(|s, _| {
        s.open_private();
        s.open_tab(NEXT);
        s.open_tab(THIRD);
    });
    settle(&mut rt);
    assert!(rt.state.b.in_private());
    let private: Vec<TabId> = rt.state.b.current().tabs.clone();
    assert_eq!(private.len(), 2);
    assert!(private.iter().all(|t| rt.state.pages.is_live(*t)));
    assert!(private.iter().all(|t| rt.state.sleep.away_since(*t).is_none()), "private tabs count nothing");

    let before = mark(&replay);
    pass(&mut rt, 13.0 * 60.0 * MIN);
    let sent = sent_since(&replay, before);
    // The normal tab left behind is out of view and falls due as any other.
    assert!(sent.contains(&ask(3, 1)), "{sent:?}");
    for t in &private {
        assert!(!sent.iter().any(|c| matches!(c, Command::AskBusy { tab, .. } | Command::CloseTab(tab) if *tab == (*t).into())), "private tab {t:?} was touched: {sent:?}");
        assert!(rt.state.pages.is_live(*t));
        assert!(!asleep(&rt, t.0));
    }

    // Explicit sleep refuses, the command is not offered and does nothing, the menu has no row.
    let background = private.iter().copied().find(|t| Some(*t) != rt.state.b.current().active).unwrap();
    let before = mark(&replay);
    rt.update(|s, tx| {
        assert!(!s.sleep_tab(background, tx.clock()));
        assert_eq!(s.sleep_others(tx.clock()), 0);
        s.open_bar(BarMode::NewTab, tx);
        s.bar.query = rune::TextEdit::new("sleep other tabs");
        assert!(!s.results().iter().any(|i| i.target == Target::Action(Action::SleepOthers)), "the private space does not offer it");
        s.close_bar(tx);
        s.run(Action::SleepOthers, tx);
    });
    settle(&mut rt);
    assert!(!sent_since(&replay, before).iter().any(|c| matches!(c, Command::CloseTab(_))));
    open_menu(&mut rt, &format!("tab-{}", background.0));
    let rows = menu_rows(&rt);
    assert!(!rows.iter().any(|(l, _, _)| l.contains("sleep") || l.contains("Sleep") || l.contains("Wake")), "{rows:?}");
}

// ---- explicit sleep ----------------------------------------------------------------------------

/// "Put to sleep" from a tab's menu closes its page at once, without asking it. The tab in view
/// shows the row disabled with "In view". A sleeping tab's menu offers "Wake tab", which selects it.
#[test]
fn put_to_sleep_and_wake_from_the_tab_menu() {
    let (mut rt, replay) = awake(&[HOME, NEXT]);

    // The tab in view: disabled, and it says why.
    open_menu(&mut rt, "tab-4");
    assert_eq!(menu_row(&rt, "Put to sleep"), Some((false, "In view".into())));
    assert_eq!(menu_row(&rt, "Wake tab"), None);
    rt.update(|s, tx| s.close_tab_menu(tx, false));
    settle(&mut rt);

    // A tab out of view: enabled, no hint. Choosing it closes the page with no question.
    open_menu(&mut rt, "tab-3");
    assert_eq!(menu_row(&rt, "Put to sleep"), Some((true, String::new())));
    let before = mark(&replay);
    menu_click(&mut rt, "Put to sleep");
    assert!(rt.state.tab_menu.is_none());
    let sent = sent_since(&replay, before);
    assert!(sent.contains(&Command::CloseTab(tab_page(3))), "{sent:?}");
    assert!(!sent.iter().any(|c| matches!(c, Command::AskBusy { .. })), "explicit sleep does not ask the page: {sent:?}");
    assert!(asleep(&rt, 3));
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "the page in view stays");
    assert!(label_of(&rt, "tab-3").ends_with(", asleep"));
    assert!(rt.state.closed.is_empty());

    // Asleep: the menu offers to wake it, and no "Put to sleep".
    open_menu(&mut rt, "tab-3");
    assert_eq!(menu_row(&rt, "Wake tab"), Some((true, String::new())));
    assert_eq!(menu_row(&rt, "Put to sleep"), None);
    let before = mark(&replay);
    menu_click(&mut rt, "Wake tab");
    assert_eq!(sent_since(&replay, before), vec![Command::CreateTab { tab: tab_page(3), url: HOME.into(), jar: 0 }, Command::FocusPage(tab_page(3))]);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    assert!(!asleep(&rt, 3));
}

/// "Sleep other tabs" on a tab's menu takes every tab of the space with a page but the ones in
/// view and the tab the menu is on; from the command bar, every one but the ones in view. Tabs
/// of another space are left alone.
#[test]
fn sleep_other_tabs_from_the_menu_and_the_command_bar() {
    let (mut rt, replay) = awake(&[HOME, NEXT, THIRD, "http://127.0.0.1:47183/four.html"]);
    // A tab with a page in the other space.
    rt.update(|s, tx| {
        s.run(Action::NextSpace, tx);
        s.open_tab("http://127.0.0.1:47183/work.html");
        s.run(Action::PrevSpace, tx);
    });
    settle(&mut rt);
    let work = TabId(7);
    assert!(rt.state.pages.is_live(work));
    assert_eq!(rt.state.b.current().active, Some(TabId(6)));

    // On tab 4's menu: 3 and 5 sleep; 4 (the menu's tab) and 6 (in view) stay awake.
    open_menu(&mut rt, "tab-4");
    assert_eq!(menu_row(&rt, "Sleep other tabs"), Some((true, String::new())));
    let before = mark(&replay);
    menu_click(&mut rt, "Sleep other tabs");
    let closed: Vec<Command> = sent_since(&replay, before).into_iter().filter(|c| matches!(c, Command::CloseTab(_))).collect();
    assert_eq!(closed, vec![Command::CloseTab(tab_page(3)), Command::CloseTab(tab_page(5))]);
    assert!(!sent_since(&replay, before).iter().any(|c| matches!(c, Command::AskBusy { .. })));
    assert_eq!([3, 4, 5, 6].map(|t| asleep(&rt, t)), [true, false, true, false]);
    assert!(rt.state.pages.is_live(work), "another space's tab is left alone");

    // Nothing else to take: on tab 4's menu the row is now disabled.
    open_menu(&mut rt, "tab-4");
    assert_eq!(menu_row(&rt, "Sleep other tabs"), Some((false, String::new())));
    rt.update(|s, tx| s.close_tab_menu(tx, false));
    settle(&mut rt);

    // From the command bar: the last awake tab out of view goes too, and a note says so.
    let before = mark(&replay);
    rt.update(|s, tx| {
        s.open_bar(BarMode::NewTab, tx);
        s.bar.query = rune::TextEdit::new("sleep other tabs");
        let row = s.results().into_iter().find(|i| i.target == Target::Action(Action::SleepOthers)).expect("the command bar offers Sleep other tabs");
        assert_eq!(row.title, "Sleep other tabs");
        s.choose(Some(row), false, tx);
    });
    settle(&mut rt);
    assert!(sent_since(&replay, before).contains(&Command::CloseTab(tab_page(4))));
    assert_eq!([3, 4, 5, 6].map(|t| asleep(&rt, t)), [true, true, true, false]);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.clone()), Some("1 tab asleep".into()));
    assert!(rt.state.pages.is_live(work));
    assert!(rt.state.closed.is_empty());

    // Again, with nothing left: it says so and closes nothing.
    let before = mark(&replay);
    rt.update(|s, tx| s.run(Action::SleepOthers, tx));
    settle(&mut rt);
    assert!(!sent_since(&replay, before).iter().any(|c| matches!(c, Command::CloseTab(_))));
    assert_eq!(rt.state.visible_toast().map(|t| t.message.clone()), Some("No other tab is awake here".into()));
    // It is a command like the others, with no key of its own.
    assert_eq!(Action::from_id("tabs.sleep_others"), Some(Action::SleepOthers));
    assert_eq!(rt.state.keymap().hint("tabs.sleep_others"), "");
}

// ---- waking -------------------------------------------------------------------------------------

/// Every way of selecting a sleeping tab makes its page again at its address: ⌃Tab, the command
/// bar's tab row, and a split. Each sends exactly the create and the focus.
#[test]
fn selecting_a_sleeping_tab_any_way_wakes_it() {
    let (mut rt, replay) = awake(&[HOME, NEXT, THIRD]);
    let sleep_all = |rt: &mut Runtime<State>| {
        rt.update(|s, tx| {
            s.sleep_others(tx.clock());
        });
        settle(rt);
    };
    sleep_all(&mut rt);
    assert_eq!([3, 4, 5].map(|t| asleep(&rt, t)), [true, true, false]);

    // ⌃Tab from the last tab wraps to the first.
    let before = mark(&replay);
    deliver(&mut rt, &replay, Event::Shortcut("tab.next".into()));
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    assert_eq!(sent_since(&replay, before), vec![Command::CreateTab { tab: tab_page(3), url: HOME.into(), jar: 0 }, Command::FocusPage(tab_page(3))]);
    assert!(!asleep(&rt, 3));

    // The command bar: the sleeping tab's own row.
    sleep_all(&mut rt);
    assert_eq!([3, 4, 5].map(|t| asleep(&rt, t)), [false, true, true]);
    let before = mark(&replay);
    rt.update(|s, tx| {
        s.open_bar(BarMode::NewTab, tx);
        s.bar.query = rune::TextEdit::new("next.html");
        let row = s.results().into_iter().find(|i| i.target == Target::Tab(TabId(4))).expect("the sleeping tab is listed");
        s.choose(Some(row), false, tx);
    });
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    assert!(sent_since(&replay, before).contains(&Command::CreateTab { tab: tab_page(4), url: NEXT.into(), jar: 0 }));
    assert!(!asleep(&rt, 4));

    // A split with a sleeping tab: its page is made to stand beside the one in view.
    assert!(asleep(&rt, 5));
    let before = mark(&replay);
    rt.update(|s, _| s.split_with(TabId(5), Side::Right));
    settle(&mut rt);
    assert!(sent_since(&replay, before).contains(&Command::CreateTab { tab: tab_page(5), url: THIRD.into(), jar: 0 }));
    assert!(!asleep(&rt, 5));
    assert_eq!(label_of(&rt, "tab-5"), rt.state.b.tab(TabId(5)).unwrap().label());
}

/// Chromium reports the page the app closed for sleep as `Closed`: the row stays and ⇧⌘T gains
/// nothing, even when the tab was woken before that news came. A page that closes itself still
/// closes its tab.
#[test]
fn a_closed_for_a_slept_page_keeps_the_row() {
    let (mut rt, replay) = awake(&[HOME, NEXT]);
    rt.update(|s, tx| assert!(s.sleep_tab(TabId(3), tx.clock())));
    settle(&mut rt);
    let before = redraws();
    deliver(&mut rt, &replay, Event::Closed(tab_page(3)));
    assert!(rt.state.b.tab(TabId(3)).is_some(), "the row stays");
    assert!(asleep(&rt, 3));
    assert!(rt.state.closed.is_empty(), "nothing to reopen");
    assert_eq!(redraws(), before, "and that news redraws nothing");

    // Slept and woken at once: the engine detached the old closing page so no stale `Closed`
    // arrives for it, and a real `window.close()` from the new page closes the tab on the first event.
    select(&mut rt, 3);
    select(&mut rt, 4);
    rt.update(|s, tx| assert!(s.sleep_tab(TabId(3), tx.clock())));
    select(&mut rt, 3);
    assert!(rt.state.pages.is_live(TabId(3)));
    deliver(&mut rt, &replay, Event::Closed(tab_page(3)));
    assert!(rt.state.b.tab(TabId(3)).is_none(), "real window.close() after sleep+wake closes the tab");
    assert_eq!(rt.state.closed.len(), 1);
}

// ---- the setting -------------------------------------------------------------------------------

/// The setting applies live: a shorter interval makes a tab already away that long fall due at
/// once, a longer one moves the deadline out, a busy page is asked again under the new
/// interval, and 0 (never) asks nothing however long the tab stays away.
#[test]
fn the_setting_changes_deadlines_live_and_zero_is_never() {
    let (mut rt, replay) = awake(&[HOME, NEXT]);
    let left = rt.state.sleep.away_since(TabId(3)).unwrap();
    assert_eq!(rt.state.config().tabs.sleep_after, 120);
    assert_eq!(rt.state.sleep.next_deadline(), Some(left + 120.0 * MIN));
    let before = mark(&replay);
    pass(&mut rt, 31.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![]);

    // From the command bar, as a person types it: `set tabs.sleep_after 30`.
    let set = |rt: &mut Runtime<State>, value: &str| {
        let query = format!("set tabs.sleep_after {value}");
        rt.update(|s, tx| {
            s.open_bar(BarMode::NewTab, tx);
            s.bar.query = rune::TextEdit::new(&query);
            let row = s.results().into_iter().next();
            assert!(matches!(row.as_ref().map(|r| &r.target), Some(Target::Mod(m)) if m.starts_with("setting:set:")), "{row:?}");
            s.choose(row, false, tx);
        });
        settle(rt);
    };
    set(&mut rt, "30");
    assert_eq!(rt.state.config().tabs.sleep_after, 30);
    assert_eq!(sent_since(&replay, before).iter().filter(|c| matches!(c, Command::AskBusy { .. })).collect::<Vec<_>>(), vec![&ask(3, 1)], "away 31 minutes, due at 30: asked at once");
    deliver(&mut rt, &replay, Event::Busy { tab: tab_page(3), req: 1, busy: true });

    // Longer: the busy page's ten-minute look is dropped with the old interval, and the new
    // deadline is four hours from when it left view.
    set(&mut rt, "4 h");
    assert_eq!(rt.state.config().tabs.sleep_after, 240);
    assert_eq!(rt.state.sleep.next_deadline(), Some(left + 240.0 * MIN));
    let before = mark(&replay);
    pass(&mut rt, 60.0 * MIN);
    assert!(!sent_since(&replay, before).iter().any(|c| matches!(c, Command::AskBusy { .. })));

    // Shorter again: judged afresh at once, though it was found busy a moment ago.
    set(&mut rt, "30");
    assert!(sent_since(&replay, before).contains(&ask(3, 2)));
    deliver(&mut rt, &replay, Event::Busy { tab: tab_page(3), req: 2, busy: true });

    // Never: nothing falls due, nothing is asked, however long. An answer still out puts
    // nothing to sleep either.
    let _cfg_guard = crate::common::TempDirGuard::new("sleep-deadlines");
    rt.state.dir = _cfg_guard.0.clone();
    set(&mut rt, "never");
    assert_eq!(rt.state.config().tabs.sleep_after, 0);
    assert_eq!(rt.state.sleep.next_deadline(), None);
    let before = mark(&replay);
    pass(&mut rt, 100.0 * 60.0 * MIN);
    assert!(!sent_since(&replay, before).iter().any(|c| matches!(c, Command::AskBusy { .. } | Command::CloseTab(_))));
    deliver(&mut rt, &replay, not_busy(3, 2));
    assert!(!asleep(&rt, 3));

    // config.toml, saved by hand with a value that is none of the choices: picked up on reload,
    // and the tab (long past five minutes away) is asked at once. A five-minute interval looks
    // again after five minutes, not ten.
    let file = rt.state.dir.join("config.toml");
    let text = std::fs::read_to_string(&file).expect("the bar saved config.toml");
    assert!(text.contains("[tabs]") && text.contains("sleep_after = 0"), "{text}");
    std::fs::write(&file, text.replace("sleep_after = 0", "sleep_after = 5")).unwrap();
    let before = mark(&replay);
    rt.state.reload_files = true;
    settle(&mut rt);
    assert_eq!(rt.state.config().tabs.sleep_after, 5);
    assert_eq!(sent_since(&replay, before).iter().filter(|c| matches!(c, Command::AskBusy { .. })).collect::<Vec<_>>(), vec![&ask(3, 3)]);
    pass(&mut rt, 4.0 * MIN);
    assert!(!sent_since(&replay, before).contains(&ask(3, 4)));
    pass(&mut rt, 1.0 * MIN);
    assert!(sent_since(&replay, before).contains(&ask(3, 4)));
    deliver(&mut rt, &replay, not_busy(3, 4));
    assert!(asleep(&rt, 3));
}

/// "Sleep tabs after…" in the command bar: typing `sleep tabs` lists the setting with its value;
/// choosing it opens the same six choices as Settings, and choosing one applies and saves it.
#[test]
fn the_command_bar_offers_sleep_tabs_after_with_the_same_choices() {
    use lointain_core::scope::{BarScope, CommandScope, FollowupTarget};
    let (mut rt, _replay) = awake(&[HOME, NEXT]);
    let _cfg_guard = crate::common::TempDirGuard::new("sleep-bar-choices");
    rt.state.dir = _cfg_guard.0.clone();
    rt.update(|s, tx| {
        s.open_bar(BarMode::NewTab, tx);
        s.bar.query = rune::TextEdit::new("sleep tabs");
        let row = s.results().into_iter().find(|i| i.target == Target::Mod("setting:open:tabs.sleep_after".into())).expect("the bar lists the setting");
        assert_eq!(row.title, "Sleep tabs after: 2 h");
        s.choose(Some(row), false, tx);
        assert!(s.bar.open, "the bar stays open on the choices");
        assert_eq!(s.bar.scope, Some(BarScope::Command(CommandScope::SettingEdit("tabs.sleep_after"))));
        let rows = s.scope_items();
        assert_eq!(rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Never", "30 min", "1 h", "2 h", "4 h", "12 h"]);
        assert_eq!(rows.iter().find(|r| r.badge == Some("Current")).map(|r| r.title.as_str()), Some("2 h"));
        let four_hours = rows.into_iter().find(|r| r.title == "4 h");
        assert_eq!(four_hours.as_ref().map(|r| r.target.clone()), Some(FollowupTarget::SetConfig { key: "tabs.sleep_after", raw: "240".into() }));
        s.choose_followup(four_hours, false, false, tx);
    });
    settle(&mut rt);
    assert!(!rt.state.bar.open);
    assert_eq!(rt.state.config().tabs.sleep_after, 240);
    let saved = std::fs::read_to_string(rt.state.dir.join("config.toml")).unwrap();
    assert_eq!(Config::parse(&saved).unwrap().tabs.sleep_after, 240);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.clone()), Some("Sleep tabs after: 4 h".into()));
    let left = rt.state.sleep.away_since(TabId(3)).unwrap();
    assert_eq!(rt.state.sleep.next_deadline(), Some(left + 240.0 * MIN), "and the deadline moved with it");
}

/// Settings → Tabs → "Sleep tabs after": the six choices, the current one checked; a click
/// applies and saves it; a value from the file that is none of them is shown as it is.
#[test]
fn settings_offers_the_choices_and_shows_a_custom_value_truthfully() {
    let (mut rt, _replay) = awake(&[HOME]);
    let _cfg_guard = crate::common::TempDirGuard::new("sleep-settings-choices");
    rt.state.dir = _cfg_guard.0.clone();
    rt.update(|s, tx| {
        s.run(Action::Settings, tx);
        s.settings.search = rune::TextEdit::new("sleep tabs");
    });
    settle(&mut rt);
    assert!(texts(&rt).contains(&"Sleep tabs after".to_string()), "{:?}", texts(&rt));
    let choices = ["0", "30", "60", "120", "240", "720"];
    let labels: Vec<String> = choices.iter().map(|c| label_of(&rt, &format!("settings-sleep-after-{c}"))).collect();
    assert_eq!(labels, ["Never", "30 min", "1 h", "2 h", "4 h", "12 h"]);
    let weight = |rt: &Runtime<State>, c: &str| {
        let all = rt.elements();
        let seg = all.iter().find(|e| e.key.as_deref() == Some(&format!("settings-sleep-after-{c}"))).unwrap().rect;
        all.iter()
            .find(|e| e.text.is_some() && e.rect[0] >= seg[0] && e.rect[1] >= seg[1] && e.rect[0] + e.rect[2] <= seg[0] + seg[2] + 0.5 && e.rect[1] + e.rect[3] <= seg[1] + seg[3] + 0.5)
            .and_then(|e| e.text_style.as_ref().map(|t| t.weight))
            .unwrap()
    };
    let chosen = |rt: &Runtime<State>| choices.iter().filter(|c| weight(rt, c) >= 600.0).map(|c| c.to_string()).collect::<Vec<_>>();
    assert_eq!(chosen(&rt), ["120"], "the default, two hours, is the chosen one");
    assert!(element(&rt, "settings-sleep-after-custom").is_none());

    click_key(&mut rt, "settings-sleep-after-240");
    assert_eq!(rt.state.config().tabs.sleep_after, 240);
    assert_eq!(chosen(&rt), ["240"]);
    let saved = std::fs::read_to_string(rt.state.dir.join("config.toml")).unwrap();
    assert_eq!(Config::parse(&saved).unwrap().tabs.sleep_after, 240);
    click_key(&mut rt, "settings-sleep-after-0");
    assert_eq!(rt.state.config().tabs.sleep_after, 0);
    assert_eq!(chosen(&rt), ["0"]);

    // 45 minutes, from the file: no choice is lit, and a line says what the value is.
    std::fs::write(rt.state.dir.join("config.toml"), "[tabs]\nsleep_after = 45\n").unwrap();
    rt.state.reload_files = true;
    settle(&mut rt);
    assert_eq!(rt.state.config().tabs.sleep_after, 45);
    assert_eq!(chosen(&rt), Vec::<String>::new());
    assert_eq!(element(&rt, "settings-sleep-after-custom").and_then(|e| e.text), Some("Now 45 min, set in config.toml.".into()));
}

// ---- the Snapshot preview ----------------------------------------------------------------------

/// Hovering a sleeping tab never wakes it and takes no screenshot: the preview says "Asleep ·
/// last seen 2 h ago" (still showing a Snapshot cached before), or just "Asleep" for a tab not
/// seen this session.
#[test]
fn the_snapshot_of_a_sleeping_tab_says_asleep_and_never_wakes_it() {
    let (mut rt, replay) = app_with(vec![Step::Got(Event::Ready)], session(&[HOME, NEXT, THIRD]));
    settle(&mut rt);
    // Tab 4 is shown once and left (tab 3 stays as restored: never seen).
    select(&mut rt, 4);
    loaded(&mut rt, &replay, 4);
    select(&mut rt, 5);
    rt.update(|s, _| {
        let px = rune::Pixels::from_rgba(2, 2, vec![200; 16]);
        s.hover_preview.seed_thumbnail(TabId(4), NEXT, px, 16);
    });
    pass(&mut rt, 120.0 * MIN);
    deliver(&mut rt, &replay, not_busy(4, 1));
    assert!(asleep(&rt, 4) && asleep(&rt, 3));

    let hover = |rt: &mut Runtime<State>, key: &str| {
        let r = element(rt, key).unwrap().rect;
        rt.pointer_move(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        for _ in 0..40 {
            rt.frame(1.0 / 60.0);
        }
    };
    let before = mark(&replay);
    hover(&mut rt, "tab-4");
    assert!(rt.state.hover_preview.is_visible());
    assert_eq!(element(&rt, "hover-preview-status-0").and_then(|e| e.text), Some("Asleep · last seen 2 h ago".into()));
    assert!(element(&rt, "hover-preview-shot").is_some(), "the Snapshot cached while it was awake still shows");
    assert_eq!(sent_since(&replay, before), vec![], "no page made, no screenshot asked");
    assert!(asleep(&rt, 4));

    hover(&mut rt, "tab-3");
    assert!(rt.state.hover_preview.is_visible());
    assert_eq!(element(&rt, "hover-preview-status-0").and_then(|e| e.text), Some("Asleep".into()));
    assert!(element(&rt, "hover-preview-shot").is_none());
    assert_eq!(sent_since(&replay, before), vec![]);
    assert!(asleep(&rt, 3));
}

// ---- start-up and headless states --------------------------------------------------------------

/// A browser with no Chromium (headless scenes, the first frames of a test) shows nothing as
/// asleep. A live one that is starting shows restored tabs out of view asleep from its first
/// frame, the tab in view awake, and Chromium becoming ready changes neither: no flicker.
#[test]
fn nothing_flickers_asleep_while_chromium_starts() {
    // No Chromium at all: every row reads as before this feature.
    let (rt, _replay) = app_with(vec![], session(&[HOME, NEXT]));
    assert!(!rt.state.engine_live);
    assert_eq!([3, 4].map(|t| asleep(&rt, t)), [false, false]);
    assert!(!label_of(&rt, "tab-3").contains("asleep"));

    // A live browser, as `main` starts it: before Chromium is ready and after, the same.
    let (mut rt, replay) = app_with(vec![], |s| {
        session(&[HOME, NEXT])(s);
        s.sleep.starting = true;
    });
    settle(&mut rt);
    assert!(!rt.state.engine_live);
    let looks = |rt: &Runtime<State>| ([3, 4].map(|t| asleep(rt, t)), label_of(rt, "tab-3"), label_of(rt, "tab-4"), title_ink(rt, 3), title_ink(rt, 4));
    let starting = looks(&rt);
    assert_eq!(starting.0, [true, false], "the restored tab out of view is asleep, the one in view is not");
    assert!(starting.1.ends_with(", asleep") && !starting.2.contains("asleep"));
    deliver(&mut rt, &replay, Event::Ready);
    assert!(rt.state.engine_live);
    assert!(rt.state.pages.is_live(TabId(4)));
    assert_eq!(looks(&rt), starting, "Chromium becoming ready changes no row");
}

// ---- cost --------------------------------------------------------------------------------------

/// The sleep timer adds no per-frame work: while tabs count toward sleep, and once everything
/// is asleep, idle frames send nothing to Chromium, make no window call and ask for no redraw.
#[test]
fn idle_frames_cost_nothing_counting_or_asleep() {
    let (mut rt, replay) = awake(&[HOME, NEXT, THIRD]);
    let idle = |rt: &mut Runtime<State>, what: &str| {
        let (sent, host) = {
            let r = replay.borrow();
            (r.sent.len(), r.host.len())
        };
        let before = redraws();
        for _ in 0..240 {
            rt.frame(1.0 / 120.0);
        }
        let r = replay.borrow();
        assert_eq!(redraws() - before, 0, "{what}: 240 idle frames asked for redraws");
        assert_eq!(r.sent.len(), sent, "{what}: 240 idle frames sent {:?}", &r.sent[sent..]);
        assert_eq!(r.host.len(), host, "{what}: 240 idle frames made window calls {:?}", &r.host[host..]);
    };
    settle(&mut rt);
    assert!(rt.state.sleep.next_deadline().is_some());
    idle(&mut rt, "two tabs counting toward sleep");

    // Both fall due, one is busy: a question is out and a look is scheduled.
    pass(&mut rt, 120.0 * MIN);
    deliver(&mut rt, &replay, Event::Busy { tab: tab_page(3), req: 1, busy: true });
    deliver(&mut rt, &replay, not_busy(4, 2));
    deliver(&mut rt, &replay, Event::Closed(tab_page(4)));
    assert_eq!([3, 4, 5].map(|t| asleep(&rt, t)), [false, true, false]);
    idle(&mut rt, "one asleep, one busy and waiting for its next look");

    // Everything out of view asleep.
    pass(&mut rt, 10.0 * MIN);
    deliver(&mut rt, &replay, not_busy(3, 3));
    deliver(&mut rt, &replay, Event::Closed(tab_page(3)));
    assert_eq!([3, 4, 5].map(|t| asleep(&rt, t)), [true, true, false]);
    assert_eq!(rt.state.sleep.next_deadline(), None);
    idle(&mut rt, "everything out of view asleep");

    // And the rules do not wake up for nothing: a day later, still nothing sent.
    let before = mark(&replay);
    pass(&mut rt, 24.0 * 60.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![]);
}

// ---- the last Snapshot before sleep ------------------------------------------------------------

/// The capture requests sent since `mark`: (request, tab).
fn captures_since(replay: &RefCell<Replay>, mark: usize) -> Vec<(u64, u64)> {
    sent_since(replay, mark)
        .into_iter()
        .filter_map(|c| match c {
            Command::Cdp { id, tab, method, .. } if method == "Page.captureScreenshot" => Some((id, tab.tab().map_or(0, |t| t.0))),
            _ => None,
        })
        .collect()
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Chromium's answer to a capture: a small real PNG.
fn screenshot() -> String {
    let (w, h) = (32u32, 20u32);
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&[90, 120, 40, 255].repeat((w * h) as usize)).unwrap();
    }
    format!(r#"{{"data":"{}"}}"#, base64(&bytes))
}

/// Three awake tabs with no Snapshot yet, tab 5 in view.
fn awake_without_snapshots() -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (mut rt, replay) = awake(&[HOME, NEXT, THIRD]);
    rt.update(|s, _| s.hover_preview.cache.clear());
    (rt, replay)
}

/// A tab that falls due with no fresh Snapshot hands one over before its page is let go: the
/// capture is asked for once, the page stays until it is answered, and the sleeping row then
/// shows that picture. Nothing is asked of the page a second time.
#[test]
fn a_tab_with_no_snapshot_takes_one_before_it_sleeps() {
    let (mut rt, replay) = awake_without_snapshots();
    rt.update(|s, _| s.hover_preview.seed_thumbnail(TabId(4), NEXT, Pixels::from_rgba(1, 1, vec![0; 4]), 4));
    let before = mark(&replay);
    pass(&mut rt, 120.0 * MIN);
    deliver(&mut rt, &replay, not_busy(3, 1));
    deliver(&mut rt, &replay, not_busy(4, 2));
    // Tab 4 had a fresh Snapshot: asleep at once. Tab 3 had none: its page is asked for one.
    assert!(asleep(&rt, 4));
    let asked = captures_since(&replay, before);
    assert_eq!(asked.iter().map(|(_, tab)| *tab).collect::<Vec<_>>(), vec![3]);
    assert!(!asleep(&rt, 3), "the page stays while its Snapshot is on its way");
    assert!(rt.state.sleep.is_snapping(TabId(3)));
    assert!(rt.state.pages.is_live(TabId(3)));
    assert!(!sent_since(&replay, before).contains(&Command::CloseTab(tab_page(3))));

    deliver(&mut rt, &replay, Event::CdpResult { id: asked[0].0, tab: tab_page(3), ok: true, result: screenshot() });
    assert!(asleep(&rt, 3), "the Snapshot came: asleep");
    assert!(!rt.state.sleep.is_snapping(TabId(3)));
    assert!(sent_since(&replay, before).contains(&Command::CloseTab(tab_page(3))));
    assert_eq!(label_of(&rt, "tab-3"), format!("{}, asleep", rt.state.b.tab(TabId(3)).unwrap().label()));
    deliver(&mut rt, &replay, Event::Closed(tab_page(3)));
    // Decoded off the UI thread, then kept for the sleeping row.
    let mut cached = false;
    for _ in 0..80 {
        let nav = rt.state.hover_preview.nav_gen(TabId(3));
        cached = rt.state.hover_preview.cache.peek(TabId(3), HOME, nav).is_some();
        if cached {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        rt.frame(1.0 / 60.0);
    }
    assert!(cached, "the last Snapshot is kept for the sleeping tab");
    assert!(asleep(&rt, 3));
    assert_eq!(captures_since(&replay, before).len(), 1, "one capture, once");
}

/// A page that gives no picture still sleeps: on a failed capture at once, and with no answer
/// at all after two seconds, by a wake the rules asked for themselves.
#[test]
fn a_page_that_gives_no_snapshot_sleeps_without_one() {
    let (mut rt, replay) = awake_without_snapshots();
    let before = mark(&replay);
    pass(&mut rt, 120.0 * MIN);
    deliver(&mut rt, &replay, not_busy(3, 1));
    deliver(&mut rt, &replay, not_busy(4, 2));
    let asked = captures_since(&replay, before);
    assert_eq!(asked.len(), 2);
    assert_eq!([3, 4].map(|t| asleep(&rt, t)), [false, false]);
    // Tab 3: Chromium says it could not capture.
    let (request, _) = asked.iter().copied().find(|(_, tab)| *tab == 3).unwrap();
    deliver(&mut rt, &replay, Event::CdpResult { id: request, tab: tab_page(3), ok: false, result: String::new() });
    assert_eq!([3, 4].map(|t| asleep(&rt, t)), [true, false]);
    // Tab 4: no answer. Short of two seconds it waits; after, it sleeps.
    rt.frame(1.0);
    assert!(!asleep(&rt, 4));
    // One step of the clock with no frame of its own in between: the rules' own wake does it.
    rt.frame(1.5);
    assert!(asleep(&rt, 4), "no Snapshot in two seconds: asleep without one");
    assert!(!rt.state.sleep.is_snapping(TabId(4)));
    assert!(sent_since(&replay, before).contains(&Command::CloseTab(tab_page(4))));
    // A late answer changes nothing and is not taken for anyone else's.
    let (late, _) = asked.iter().copied().find(|(_, tab)| *tab == 4).unwrap();
    deliver(&mut rt, &replay, Event::CdpResult { id: late, tab: tab_page(4), ok: true, result: screenshot() });
    assert_eq!([3, 4, 5].map(|t| asleep(&rt, t)), [true, true, false]);
}

/// A tab shown again while its last Snapshot is on its way stays awake, and "Put to sleep" and
/// "Sleep other tabs" take the same Snapshot first.
#[test]
fn a_tab_shown_again_stays_awake_and_explicit_sleep_takes_a_snapshot_too() {
    let (mut rt, replay) = awake_without_snapshots();
    let before = mark(&replay);
    rt.update(|s, tx| assert!(s.sleep_tab(TabId(3), tx.clock()), "taken: it will sleep"));
    settle(&mut rt);
    let asked = captures_since(&replay, before);
    assert_eq!(asked.iter().map(|(_, tab)| *tab).collect::<Vec<_>>(), vec![3]);
    assert!(!asleep(&rt, 3) && rt.state.sleep.is_snapping(TabId(3)));
    // Asked again while waiting: still one capture.
    rt.update(|s, tx| assert!(s.sleep_tab(TabId(3), tx.clock())));
    assert_eq!(captures_since(&replay, before).len(), 1);

    // The person goes back to it before the picture comes: it stays awake.
    select(&mut rt, 3);
    deliver(&mut rt, &replay, Event::CdpResult { id: asked[0].0, tab: tab_page(3), ok: true, result: screenshot() });
    assert!(!asleep(&rt, 3));
    assert!(rt.state.pages.is_live(TabId(3)));
    assert!(!sent_since(&replay, before).contains(&Command::CloseTab(tab_page(3))));
    pass(&mut rt, 5.0);
    assert!(!asleep(&rt, 3), "and the deadline does not take it either");

    // Sleep other tabs: both others hand over a Snapshot, then sleep.
    let before = mark(&replay);
    rt.update(|s, tx| assert_eq!(s.sleep_others(tx.clock()), 2));
    settle(&mut rt);
    let asked = captures_since(&replay, before);
    assert_eq!(asked.len(), 2);
    for (request, tab) in asked {
        deliver(&mut rt, &replay, Event::CdpResult { id: request, tab: tab_page(tab), ok: true, result: screenshot() });
    }
    assert_eq!([3, 4, 5].map(|t| asleep(&rt, t)), [false, true, true]);
}

/// Opt-in awake-tab cap (`[tabs] max_awake`, default 0 = no limit, 30 s grace period):
/// - Leaves tabs alone during the 30 s grace period.
/// - After 30 s, asks the oldest viewed, non-kept background tabs in LRU order; busy tabs,
///   kept/pinned tabs, unread background tabs, tabs marked "Keep awake", and in-view tabs
///   (active + split partner) are never evicted.
/// - Works independently of `[tabs] sleep_after = 0` ("Never").
#[test]
fn working_set_awake_tab_cap_respects_grace_lru_busy_and_split() {
    use lointain::sleep::{CAP_GRACE_SECS, effective_max_awake, status_line};

    assert_eq!(effective_max_awake(0), 0);
    assert_eq!(effective_max_awake(5), 5);
    assert_eq!(CAP_GRACE_SECS, 30.0);

    // 7 open tabs (ids 3..=9, active = 9), opt in to max_awake = 5.
    let urls = [
        "http://127.0.0.1:47183/1.html",
        "http://127.0.0.1:47183/2.html",
        "http://127.0.0.1:47183/3.html",
        "http://127.0.0.1:47183/4.html",
        "http://127.0.0.1:47183/5.html",
        "http://127.0.0.1:47183/6.html",
        "http://127.0.0.1:47183/7.html",
    ];
    let (mut rt, replay) = awake(&urls);
    rt.update(|s, _| { let _ = s.set_setting("tabs.max_awake", lointain_core::config_edit::TomlValue::Int(5)); });
    settle(&mut rt);
    let asks_since = |since: usize| -> Vec<(u64, u64)> {
        sent_since(&replay, since)
            .into_iter()
            .filter_map(|c| match c {
                Command::AskBusy { tab, req } => Some((tab.tab().map_or(0, |t| t.0), req)),
                _ => None,
            })
            .collect()
    };

    // Leaving a tab for 10 seconds (< 30 s grace) triggers zero cap evictions.
    let before = mark(&replay);
    pass(&mut rt, 10.0);
    assert!(asks_since(before).is_empty(), "30 s grace period protects freshly left tabs");

    // Once 30 s elapses, the 2 oldest background tabs (3, 4) are asked in LRU order.
    pass(&mut rt, 22.0);
    let asked = asks_since(before);
    let asked_tabs: Vec<u64> = asked.iter().map(|(t, _)| *t).collect();
    assert_eq!(asked_tabs, vec![3, 4], "oldest background tabs asked first: {asked_tabs:?}");

    // Tab 3 is busy (stays awake); tab 4 is not busy (sleeps with cap status line & toast).
    let before_close = mark(&replay);
    for (tab, req) in asked {
        deliver(&mut rt, &replay, Event::Busy { tab: tab_page(tab), req, busy: tab == 3 });
    }
    assert!(!asleep(&rt, 3), "busy tab stays awake");
    assert!(asleep(&rt, 4), "non-busy excess tab sleeps");
    assert_eq!(status_line(&rt.state, TabId(4)).as_deref(), Some("Asleep · over awake tab limit"));
    assert!(rt.state.visible_toast().is_some(), "first cap sleep shows a quiet notice toast");
    assert!(!asleep(&rt, 8) && !asleep(&rt, 9), "MRU background tab (8) and active tab (9) stay awake");
    let closed_sent = sent_since(&replay, before_close);
    assert!(closed_sent.contains(&Command::CloseTab(tab_page(4))));
    assert!(!closed_sent.contains(&Command::CloseTab(tab_page(3))));

    // Kept tabs, per-tab "Keep awake", and split partner are NEVER evicted even when max_awake = 1.
    let before_split_cap = mark(&replay);
    rt.update(|s, _| {
        s.b.keep_tab(TabId(5)).unwrap();
        s.sleep.toggle_keep_awake(TabId(6));
        let _ = s.set_setting("tabs.max_awake", lointain_core::config_edit::TomlValue::Int(1));
        s.b.split(TabId(9), TabId(8), Side::Right).unwrap();
    });
    settle(&mut rt);
    pass(&mut rt, CAP_GRACE_SECS + 1.0);
    for (tab, req) in asks_since(before_split_cap) {
        assert!(!matches!(tab, 5 | 6 | 8 | 9), "kept, keep-awake, and split tabs must never be asked: tab={tab}");
        if tab != 3 {
            deliver(&mut rt, &replay, Event::Busy { tab: tab_page(tab), req, busy: false });
        }
    }
    assert!(!asleep(&rt, 5), "kept tab stays awake");
    assert!(!asleep(&rt, 6), "keep-awake tab stays awake");
    assert!(!asleep(&rt, 8) && !asleep(&rt, 9), "both tabs of the split pair stay awake");
    assert!(asleep(&rt, 7), "ordinary excess tab 7 sleeps");

    // Nor is a tab a running agent drives, though the limit is long past; handed back, it is.
    let mut folder = None;
    rt.update(|s, _| {
        let sp = s.b.active_space;
        let f = s.b.create_agent_folder(sp, "Run", "claude").unwrap();
        s.b.place_tab_at(TabId(3), sp, lointain_core::Placement::Folder(f), 0).unwrap();
        folder = Some((sp, f));
    });
    let running = mark(&replay);
    pass(&mut rt, 700.0);
    rt.update(|s, _| s.sleep.mark_stale()); // the limit is looked at once its last question is long given up
    pass(&mut rt, 1.0);
    assert!(asks_since(running).iter().all(|(t, _)| *t != 3), "a running agent's tab is never asked to sleep");
    rt.update(|s, _| {
        let (sp, f) = folder.unwrap();
        s.b.hand_back_folder(sp, f).unwrap();
        s.sleep.mark_stale();
    });
    let done = mark(&replay);
    pass(&mut rt, 700.0);
    assert!(asks_since(done).iter().any(|(t, _)| *t == 3), "handed back, it is asked like any other, though it never answered the last question");
}

#[test]
fn max_awake_zero_is_default_and_works_independently_of_sleep_after_never() {
    use lointain::sleep::CAP_GRACE_SECS;
    let urls = [
        "http://127.0.0.1:47183/1.html",
        "http://127.0.0.1:47183/2.html",
        "http://127.0.0.1:47183/3.html",
        "http://127.0.0.1:47183/4.html",
        "http://127.0.0.1:47183/5.html",
        "http://127.0.0.1:47183/6.html",
        "http://127.0.0.1:47183/7.html",
    ];
    let (mut rt, replay) = awake(&urls);
    assert_eq!(rt.state.config().tabs.max_awake, 0, "default is No limit");
    let before = mark(&replay);
    pass(&mut rt, CAP_GRACE_SECS + 10.0);
    let asks = sent_since(&replay, before).into_iter().filter(|c| matches!(c, Command::AskBusy { .. })).count();
    assert_eq!(asks, 0, "default max_awake = 0 never evicts");
    assert_eq!(rt.state.pages.live_count(), 7);

    // Setting sleep_after = 0 ("Never") with max_awake = 5 still enforces max_awake independently.
    let before2 = mark(&replay);
    rt.update(|s, _| {
        let _ = s.set_setting("tabs.sleep_after", lointain_core::config_edit::TomlValue::Int(0));
        let _ = s.set_setting("tabs.max_awake", lointain_core::config_edit::TomlValue::Int(5));
    });
    settle(&mut rt);
    pass(&mut rt, CAP_GRACE_SECS + 1.0);
    let asks2: Vec<u64> = sent_since(&replay, before2)
        .into_iter()
        .filter_map(|c| match c {
            Command::AskBusy { tab, .. } => Some(tab.tab().map_or(0, |t| t.0)),
            _ => None,
        })
        .collect();
    assert_eq!(asks2, vec![3, 4], "max_awake works independently of sleep_after = 0");
}

#[test]
fn many_awake_discovery_toast_opens_settings_and_cap_toast_fires_once() {
    use lointain::sleep::CAP_GRACE_SECS;
    use lointain_core::toast::ToastAction;

    // 15 awake tabs with default max_awake = 0 triggers the one-time discovery toast with an
    // "Open Settings" action button, and activating it opens Settings.
    let urls: Vec<String> = (1..=15).map(|i| format!("http://127.0.0.1:47183/t{i}.html")).collect();
    let url_refs: Vec<&str> = urls.iter().map(|s| s.as_str()).collect();
    let (mut rt, replay) = awake(&url_refs);
    assert_eq!(rt.state.config().tabs.max_awake, 0);
    let toast = rt.state.visible_toast().expect("15+ awake tabs shows discovery toast");
    assert!(toast.message.contains("15+ tabs awake"), "unexpected toast: {}", toast.message);
    assert_eq!(toast.action, Some(ToastAction::OpenSettings));
    assert!(
        toast.remaining_ms.unwrap_or(0) > lointain_core::toast::PLAIN_MS,
        "action toast stays visible longer than plain 4 s toast (remaining_ms={:?})",
        toast.remaining_ms
    );

    rt.update(|s, tx| {
        s.run_toast_action(&ToastAction::OpenSettings, tx);
    });
    settle(&mut rt);
    assert!(rt.state.visible_toast().is_none(), "action dismissed the discovery toast");
    assert!(
        rt.state.b.active_tab().is_some_and(|t| t.url == lointain_core::url::SETTINGS_URL),
        "OpenSettings action opened Settings"
    );
    assert_eq!(rt.state.settings.section, lointain::settings::Section::Tabs, "on the page that holds it");

    // Discovery toast must not repeat once shown.
    pass(&mut rt, 2.0);
    assert!(rt.state.visible_toast().is_none(), "discovery toast fires at most once");

    // Enabling max_awake = 5 sleeps excess idle tabs and fires the cap toast once.
    let before = mark(&replay);
    rt.update(|s, _| {
        let _ = s.set_setting("tabs.max_awake", lointain_core::config_edit::TomlValue::Int(5));
    });
    settle(&mut rt);
    pass(&mut rt, CAP_GRACE_SECS + 1.0);
    let asks: Vec<(u64, u64)> = sent_since(&replay, before)
        .into_iter()
        .filter_map(|c| match c {
            Command::AskBusy { tab, req } => Some((tab.tab().map_or(0, |t| t.0), req)),
            _ => None,
        })
        .collect();
    assert!(!asks.is_empty(), "cap asks idle excess tabs");
    for (tab, req) in asks {
        deliver(&mut rt, &replay, Event::Busy { tab: tab_page(tab), req, busy: false });
    }
    let cap_toast = rt.state.visible_toast().expect("first cap sleep shows toast");
    assert!(
        cap_toast.message.contains("Put an idle tab to sleep to stay under 5 awake tabs"),
        "unexpected cap toast: {}",
        cap_toast.message
    );
}

/// Scenario 14: a tab closed while its busy question is out: the late answer changes nothing.
#[test]
fn scenario_14_a_late_busy_answer_for_a_closed_tab_does_nothing() {
    let (mut rt, replay) = awake(&[HOME, NEXT]);
    let before = mark(&replay);
    pass(&mut rt, 120.0 * MIN);
    assert_eq!(sent_since(&replay, before), vec![ask(3, 1)], "the question is out");
    rt.state.close(TabId(3));
    settle(&mut rt);
    let closed = mark(&replay);
    deliver(&mut rt, &replay, not_busy(3, 1));
    assert_eq!(sent_since(&replay, closed), vec![]);
    assert!(rt.state.b.tab(TabId(3)).is_none());
    assert_state_invariants(&rt.state, "scenario_14");
}

/// Late Chromium events for a sleeping, kept-closed, or removed tab must write nothing, send no
/// commands, and cost zero redraws; sleeping also clears per-page state (`secure`, `zoom`, `jar`,
/// pending visit) while keeping tab mute, icon, and sleep preferences.
#[test]
fn late_page_events_for_asleep_kept_closed_and_closed_tabs_are_ignored() {
    let (mut rt, replay) = awake(&[HOME, NEXT, THIRD, "http://127.0.0.1:47183/fourth.html"]);
    let (asleep_id, kept_id, closed_id) = (TabId(3), TabId(4), TabId(5));

    // Seed live per-page state on all three tabs before sleeping / closing them.
    rt.update(|s, _| {
        for id in [asleep_id, kept_id, closed_id] {
            s.pages.set_secure(id, true);
            s.pages.set_zoom(id, lointain::zoom::ZoomLevel { percent: 150, can_in: true, can_out: true });
            s.favicons.insert(id, rune::Pixels::from_rgba(1, 1, vec![1, 2, 3, 255]));
            s.favicon_origin.insert(id, "http://127.0.0.1:47183".into());
        }
        s.toggle_tab_mute(asleep_id);
        s.b.keep_tab(kept_id).unwrap();
    });
    settle(&mut rt);

    // 1. Sleep tab 3, close kept tab 4 (row stays), close regular tab 5 (removed).
    rt.update(|s, tx| {
        assert!(s.sleep_tab(asleep_id, tx.clock()));
        s.close(kept_id);
        s.close(closed_id);
    });
    settle(&mut rt);

    // Sleep clears per-page state while keeping mute and favicon.
    assert!(!rt.state.pages.is_live(asleep_id));
    assert!(rt.state.pages.secure(asleep_id).is_none(), "sleep must clear secure");
    assert!(rt.state.pages.zoom(asleep_id).is_none(), "sleep must clear zoom");
    assert!(rt.state.pages.jar(asleep_id).is_none(), "sleep must clear live jar");
    assert!(rt.state.audio.is_tab_muted(asleep_id), "sleep preserves tab mute");
    assert!(rt.state.favicons.contains_key(&asleep_id), "sleep preserves tab icon");
    assert!(rt.state.favicons.contains_key(&kept_id), "kept-closed preserves tab icon");

    // 2. Deliver every late page event to all three non-live tabs.
    let before_cmds = mark(&replay);
    let before_redraws = redraws();
    for id in [asleep_id, kept_id, closed_id] {
        let k = id.0;
        let late = [
            Event::Loading { tab: tab_page(k), loading: true, back: true, forward: true, secure: true },
            Event::Loading { tab: tab_page(k), loading: false, back: true, forward: false, secure: true },
            Event::Url(tab_page(k), "https://stale.example/late".into()),
            Event::Title(tab_page(k), "Stale late title".into()),
            Event::Favicon(tab_page(k), "https://stale.example/favicon.ico".into()),
            Event::FaviconRgba(tab_page(k), 1, 1, vec![9, 9, 9, 255]),
            Event::Loaded(tab_page(k)),
            Event::LoadFailed(tab_page(k), "https://stale.example/".into()),
            Event::LoadFailedDetail { tab: tab_page(k), url: "https://stale.example/".into(), code: -105, error: "ERR_NAME_NOT_RESOLVED".into() },
            Event::Crashed(tab_page(k)),
            Event::CrashedDetail { tab: tab_page(k), status: "crashed".into(), code: 11, error: String::new() },
            Event::Audio { tab: tab_page(k), playing: true },
            Event::Zoom { tab: tab_page(k), percent: 175, can_in: true, can_out: true },
            Event::Closed(tab_page(k)),
        ];
        for ev in late {
            deliver(&mut rt, &replay, ev);
        }
    }

    assert_eq!(redraws(), before_redraws, "late events for non-live tabs must cost zero redraws");
    assert_eq!(sent_since(&replay, before_cmds), vec![], "late events for non-live tabs must send no commands");
    for id in [asleep_id, kept_id, closed_id] {
        assert!(rt.state.pages.nav(id).is_none(), "no stale nav for {id:?}");
        assert!(rt.state.pages.secure(id).is_none(), "no stale secure for {id:?}");
        assert!(rt.state.pages.recovery(id).is_none(), "no stale recovery for {id:?}");
        assert!(rt.state.pages.zoom(id).is_none(), "no stale zoom for {id:?}");
        assert!(!rt.state.audio.is_playing(id), "no stale audio playing for {id:?}");
    }
    assert_eq!(rt.state.b.tab(asleep_id).unwrap().url, HOME);
    assert!(!rt.state.b.tab(asleep_id).unwrap().loading);
    assert_eq!(rt.state.b.tab(kept_id).unwrap().url, NEXT);
    assert!(!rt.state.b.tab(kept_id).unwrap().open);
    assert!(rt.state.b.tab(closed_id).is_none());
    assert!(!rt.state.favicons.contains_key(&closed_id));
    // Late CrashedDetail for non-live tabs does not pollute session failure reports either.
    rt.update(|s, tx| {
        s.bar_inline = true;
        s.run(lointain_core::commands::Action::Feedback, tx);
        s.reports.card.as_mut().expect("feedback card opens").reading = true;
    });
    rt.frame(0.0);
    rt.frame(0.016);
    let report_text = crate::common::info_of(&rt, "report-text").expect("report text renders").text.unwrap();
    assert!(
        !report_text.contains("RECENT FAILURES"),
        "late CrashedDetail for non-live tabs must not record a failure:\n{report_text}"
    );
    rt.update(|s, _| s.reports.card = None);

    // 3. Waking the sleeping tab later starts clean (no stale recovery screen) and accepts fresh zoom.
    select(&mut rt, asleep_id.0);
    assert!(rt.state.pages.is_live(asleep_id));
    assert!(!rt.state.is_recovery_tab(asleep_id));
    deliver(&mut rt, &replay, Event::Zoom { tab: asleep_id.into(), percent: 125, can_in: true, can_out: true });
    assert_eq!(rt.state.zoom_of(asleep_id).percent, 125);
}

fn seed_parity_tab_maps(s: &mut State, ids: &[TabId]) {
    for (idx, &id) in ids.iter().enumerate() {
        let origin = format!("https://site-{idx}.example");
        s.pages.set_nav(id, lointain::state::Nav { back: true, forward: true });
        s.pages.set_secure(id, true);
        s.pages.set_pending(id, format!("{origin}/pending"));
        s.pages.set_zoom(id, lointain::zoom::ZoomLevel { percent: 125, can_in: true, can_out: true });
        s.favicons.insert(id, Pixels::from_rgba(1, 1, vec![idx as u8, 2, 3, 255]));
        s.favicon_origin.insert(id, origin);
        s.pages.mark_transient_download(id);
        s.pages.record_hint_question(900 + idx as u64, id);
        s.hover_preview.seed_thumbnail(id, s.b.tab(id).unwrap().url.clone(), Pixels::from_rgba(1, 1, vec![5; 4]), 4);
        s.toggle_tab_mute(id);
        s.on_audio_event(id.into(), true);
    }
}

fn leaked_page_maps(s: &State, id: TabId) -> Vec<&'static str> {
    let mut leaked = Vec::new();
    if s.pages.is_live(id) {
        leaked.push("live");
    }
    if s.pages.jar(id).is_some() {
        leaked.push("jar");
    }
    if s.pages.nav(id).is_some() {
        leaked.push("nav");
    }
    if s.pages.secure(id).is_some() {
        leaked.push("secure");
    }
    if s.pages.recovery(id).is_some() {
        leaked.push("recovery");
    }
    if s.pages.has_pending(id) {
        leaked.push("pending");
    }
    if s.pages.zoom(id).is_some() {
        leaked.push("zoom");
    }
    leaked
}

/// Cleanup parity for `sleep_live_page` (`sleep_tab`): clears all page-lifetime state in `Pages`
/// (`live`/`jar`, `nav`, `secure`, `recovery`, `pending`, `zoom`, `transient_download`,
/// `hint_questions`), `find.tab`/`find.found`, `link_status`, and audio playing while keeping tab
/// identity, favicon, `hinted`, mute, hover thumbnail, and keep-awake pin. (Immediate cleanup of
/// `transient_download`, `hint_questions`, `find`, and `link_status` is also pinned in
/// `put_to_sleep_clears_transient_download_hint_questions_find_and_link_status`.)
#[test]
fn cleanup_parity_put_to_sleep_clears_all_page_state_and_preserves_tab_state() {
    let (mut rt, replay) = awake(&["https://sleep-target.example/login", "https://active-stay.example/"]);
    let (sleep_id, active_id) = (TabId(3), TabId(4));
    // Trigger the real sign-in hint flow while `sleep_id` is active so `hinted` is populated.
    select(&mut rt, sleep_id.0);
    let before = mark(&replay);
    deliver(&mut rt, &replay, Event::Loaded(sleep_id.into()));
    let hint_req = sent_since(&replay, before)
        .into_iter()
        .find_map(|c| match c {
            Command::CookiesElsewhere { tab, req, .. } if tab == sleep_id.into() => Some(req),
            _ => None,
        })
        .expect("sign-in page sent CookiesElsewhere before sleep");
    deliver(&mut rt, &replay, Event::CookiesElsewhere { tab: sleep_id.into(), req: hint_req, jars: vec![] });
    select(&mut rt, active_id.0);

    rt.update(|s, _| {
        seed_parity_tab_maps(s, &[sleep_id]);
        s.pages.set_recovery(sleep_id, lointain::recovery::RecoveryState::unavailable("https://sleep-target.example/login"));
        s.sleep.toggle_keep_awake(sleep_id);
    });
    settle(&mut rt);

    rt.update(|s, tx| {
        s.find.tab = Some(sleep_id);
        s.link_status.active = Some(lointain::link_status::ActiveStatus {
            tab: sleep_id,
            raw_url: "https://hover.example/".into(),
            formatted: lointain_core::link_status::format_link_url("https://hover.example/").unwrap(),
            dodge_right: false,
        });
        assert!(s.pages.is_failed(sleep_id), "precondition: recovery seeded before sleep");
        assert!(s.sleep_tab(sleep_id, tx.clock()));
    });
    settle(&mut rt);

    assert_eq!(leaked_page_maps(&rt.state, sleep_id), Vec::<&str>::new(), "sleep_live_page leaked page-lifetime maps");
    assert!(!rt.state.pages.has_any_state(sleep_id), "sleep_live_page clears every page record and hint question");
    assert!(!rt.state.audio.is_playing(sleep_id), "sleep clears playing state");
    assert!(rt.state.audio.is_tab_muted(sleep_id), "sleep preserves tab mute");
    assert!(rt.state.favicons.contains_key(&sleep_id) && rt.state.favicon_origin.contains_key(&sleep_id), "sleep preserves favicon");
    assert!(rt.state.sleep.is_kept_awake(sleep_id), "sleep preserves session keep-awake flag");
    assert!(rt.state.sleep.last_seen(sleep_id).is_some(), "sleep records last_seen");
    let nav_gen = rt.state.hover_preview.nav_gen(sleep_id);
    let sleep_url = rt.state.b.tab(sleep_id).unwrap().url.clone();
    assert!(rt.state.hover_preview.cache.peek(sleep_id, &sleep_url, nav_gen).is_some(), "sleep preserves hover snapshot");
    assert_eq!(rt.state.find.tab, None, "sleep clears find.tab");
    assert_eq!(rt.state.link_status.active, None, "sleep clears link_status");

    // Waking `sleep_id` and delivering `Loaded` again sends no second `CookiesElsewhere`, proving
    // `hinted` survived `sleep_live_page` so sign-in hints do not repeat on wake.
    select(&mut rt, sleep_id.0);
    let after_wake = mark(&replay);
    deliver(&mut rt, &replay, Event::Loaded(sleep_id.into()));
    assert!(
        !sent_since(&replay, after_wake).iter().any(|c| matches!(c, Command::CookiesElsewhere { tab, .. } if *tab == sleep_id.into())),
        "sleep must preserve `hinted` so waking a tab does not re-ask CookiesElsewhere"
    );
    assert_state_invariants(&rt.state, "cleanup-parity-put-to-sleep");
}

/// Regression (PR A2): `sleep_live_page` atomically drops the per-page record (clearing
/// `transient_download` and `hint_questions`) and immediately clears `find.tab` and `link_status`
/// without waiting for next-frame `poll`.
#[test]
fn put_to_sleep_clears_transient_download_hint_questions_find_and_link_status() {
    let (mut rt, _replay) = awake(&["https://sleep-target.example/login", "https://active-stay.example/"]);
    let sleep_id = TabId(3);
    rt.update(|s, _| {
        seed_parity_tab_maps(s, &[sleep_id]);
    });
    settle(&mut rt);

    let mut immediate_leftovers = Vec::new();
    rt.update(|s, tx| {
        s.find.searched = "remembered".into();
        s.find.tab = Some(sleep_id);
        s.find.found = Some(lointain::find::Found { count: 4, active: 2 });
        s.link_status.active = Some(lointain::link_status::ActiveStatus {
            tab: sleep_id,
            raw_url: "https://hover.example/".into(),
            formatted: lointain_core::link_status::format_link_url("https://hover.example/").unwrap(),
            dodge_right: false,
        });
        assert!(s.sleep_tab(sleep_id, tx.clock()));
        if s.find.tab == Some(sleep_id) {
            immediate_leftovers.push("find.tab");
        }
        if s.find.found.is_some() {
            immediate_leftovers.push("find.found");
        }
        if s.find.searched != "remembered" {
            immediate_leftovers.push("find.searched_lost_when_closed");
        }
        if s.link_status.active.as_ref().map(|a| a.tab) == Some(sleep_id) {
            immediate_leftovers.push("link_status");
        }
    });
    settle(&mut rt);

    let mut persistent_leftovers = Vec::new();
    if rt.state.pages.is_transient_download(sleep_id) {
        persistent_leftovers.push("transient_download");
    }
    if rt.state.pages.has_hint_question_for(sleep_id) {
        persistent_leftovers.push("hint_questions");
    }
    assert_eq!(
        (immediate_leftovers, persistent_leftovers),
        (Vec::<&str>::new(), Vec::<&str>::new()),
        "sleep_live_page must immediately clear find.tab, link_status, transient_download, and hint_questions"
    );
    assert!(!rt.state.pages.has_any_state(sleep_id));
}

/// Cleanup parity for closing a kept link (`hold_or_close` + `forget_tab(keep_icon = true)`):
/// captures the live page into `held`, clears all page maps, closes tab-bound popovers
/// (`site_info`, `zoom_popover`, `nav_history`), drops audio state, and preserves the icon.
#[test]
fn cleanup_parity_forget_tab_kept_link_closes_popovers_and_keeps_icon() {
    let (mut rt, replay) = awake(&["https://kept-target.example/login", "https://active-stay.example/"]);
    let kept_id = TabId(3);
    // Populate `hinted` on `kept_id` via real sign-in hint flow before closing.
    select(&mut rt, kept_id.0);
    let before_hint = mark(&replay);
    deliver(&mut rt, &replay, Event::Loaded(kept_id.into()));
    let hint_req = sent_since(&replay, before_hint)
        .into_iter()
        .find_map(|c| match c {
            Command::CookiesElsewhere { tab, req, .. } if tab == kept_id.into() => Some(req),
            _ => None,
        })
        .expect("sign-in page sent CookiesElsewhere before close");
    deliver(&mut rt, &replay, Event::CookiesElsewhere { tab: kept_id.into(), req: hint_req, jars: vec![] });

    rt.update(|s, _| {
        s.b.keep_tab(kept_id).unwrap();
        seed_parity_tab_maps(s, &[kept_id]);
    });
    settle(&mut rt);

    select(&mut rt, kept_id.0);
    rt.update(|s, tx| {
        s.find.tab = Some(kept_id);
        s.link_status.active = Some(lointain::link_status::ActiveStatus {
            tab: kept_id,
            raw_url: "https://hover.example/".into(),
            formatted: lointain_core::link_status::format_link_url("https://hover.example/").unwrap(),
            dodge_right: false,
        });
        s.toggle_site_info(tx);
        s.open_zoom_popover(kept_id, false, tx);
        s.nav_history.seed_open(kept_id, lointain::nav_history::NavDirection::Back, [0.0, 0.0, 20.0, 20.0], false, vec![], 0);
        s.site_info.get_or_insert_with(|| lointain::site_info::SiteInfo {
            tab: kept_id,
            origin: "https://kept-target.example".into(),
            url: "https://kept-target.example/login".into(),
            host: "kept-target.example".into(),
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
        assert!(s.site_info.is_some() && s.zoom_popover.is_some() && s.nav_history.open.is_some());
        s.close(kept_id);
    });
    settle(&mut rt);

    let mut leftovers = leaked_page_maps(&rt.state, kept_id);
    if rt.state.pages.is_transient_download(kept_id) {
        leftovers.push("transient_download");
    }
    if rt.state.pages.has_hint_question_for(kept_id) {
        leftovers.push("hint_questions");
    }
    if rt.state.find.tab.is_some() {
        leftovers.push("find.tab");
    }
    if rt.state.link_status.active.is_some() {
        leftovers.push("link_status");
    }
    if rt.state.site_info.is_some() {
        leftovers.push("site_info");
    }
    if rt.state.zoom_popover.is_some() {
        leftovers.push("zoom_popover");
    }
    if rt.state.nav_history.open.is_some() {
        leftovers.push("nav_history");
    }
    assert_eq!(leftovers, Vec::<&str>::new(), "forget_tab(keep_icon=true) leaked per-tab state");
    assert!(!rt.state.audio.is_playing(kept_id) && !rt.state.audio.is_tab_muted(kept_id), "forget_tab drops tab audio state (held page saved a copy)");
    assert!(rt.state.favicons.contains_key(&kept_id) && rt.state.favicon_origin.contains_key(&kept_id), "keep_icon=true preserves favicon");
    assert!(rt.state.held.tabs().contains(&kept_id), "hold_or_close captured live page before forget_tab");

    // Reopening the closed kept link and loading its sign-in page sends a fresh CookiesElsewhere,
    // proving `forget_tab` cleared `hinted`.
    select(&mut rt, kept_id.0);
    let after_reopen = mark(&replay);
    deliver(&mut rt, &replay, Event::Loaded(kept_id.into()));
    assert!(
        sent_since(&replay, after_reopen).iter().any(|c| matches!(c, Command::CookiesElsewhere { tab, .. } if *tab == kept_id.into())),
        "forget_tab must clear `hinted` so a reopened kept link can ask CookiesElsewhere again"
    );
    assert_state_invariants(&rt.state, "cleanup-parity-kept-link");
}

/// Cleanup parity for closing regular and failed tabs (`hold_or_close` + `forget_tab(keep_icon = false)`):
/// clears every per-tab map including favicons, `hovered`, `focused_tab`, and `recovery`, holding
/// healthy pages while closing failed pages immediately without holding.
#[test]
fn cleanup_parity_forget_tab_regular_and_failed_tab_clears_all_maps() {
    let (mut rt, _replay) = awake(&["https://regular-target.example/login", "https://broken-target.example/login", "https://active-stay.example/"]);
    let (regular_id, broken_id) = (TabId(3), TabId(4));
    rt.update(|s, _| {
        seed_parity_tab_maps(s, &[regular_id, broken_id]);
        s.pages.set_recovery(broken_id, lointain::recovery::RecoveryState::unavailable("https://broken-target.example/login"));
        s.hovered = Some(regular_id);
        s.focused_tab = Some(regular_id);
    });
    settle(&mut rt);

    rt.state.find.tab = Some(regular_id);
    rt.state.link_status.active = Some(lointain::link_status::ActiveStatus {
        tab: regular_id,
        raw_url: "https://hover.example/".into(),
        formatted: lointain_core::link_status::format_link_url("https://hover.example/").unwrap(),
        dodge_right: false,
    });
    rt.state.close(regular_id);
    settle(&mut rt);

    let mut leftovers = leaked_page_maps(&rt.state, regular_id);
    if rt.state.pages.is_transient_download(regular_id) {
        leftovers.push("transient_download");
    }
    if rt.state.favicons.contains_key(&regular_id) {
        leftovers.push("favicons");
    }
    if rt.state.favicon_origin.contains_key(&regular_id) {
        leftovers.push("favicon_origin");
    }
    if rt.state.pages.has_hint_question_for(regular_id) {
        leftovers.push("hint_questions");
    }
    if rt.state.find.tab.is_some() {
        leftovers.push("find.tab");
    }
    if rt.state.link_status.active.is_some() {
        leftovers.push("link_status");
    }
    if rt.state.hovered.is_some() {
        leftovers.push("hovered");
    }
    if rt.state.focused_tab.is_some() {
        leftovers.push("focused_tab");
    }
    assert_eq!(leftovers, Vec::<&str>::new(), "forget_tab(keep_icon=false) leaked per-tab state");
    assert!(!rt.state.audio.is_playing(regular_id) && !rt.state.audio.is_tab_muted(regular_id));
    assert!(rt.state.held.tabs().contains(&regular_id), "hold_or_close captured live page before forget_tab");

    assert!(rt.state.pages.is_failed(broken_id));
    rt.state.close(broken_id);
    settle(&mut rt);
    assert_eq!(leaked_page_maps(&rt.state, broken_id), Vec::<&str>::new(), "forget_tab on failed tab leaked page maps");
    assert!(!rt.state.held.tabs().contains(&broken_id), "failed tab is never held");
    assert_state_invariants(&rt.state, "cleanup-parity-regular-and-failed");
}

/// Late `Url`, real in-flight `CookiesElsewhere`, `Found`, and unsolicited `LinkStatus` events
/// arriving after a tab goes to sleep must be rejected without mutating the sleeping tab,
/// posting a toast, or sending commands.
#[test]
fn late_events_for_slept_tab_ignore_url_cookies_elsewhere_find_and_link_status() {
    let (mut rt, replay) = awake(&["https://github.com/login", THIRD]);
    let (slept_id, active_id) = (TabId(3), TabId(4));

    let before = mark(&replay);
    deliver(&mut rt, &replay, Event::Loaded(slept_id.into()));
    let hint_req = sent_since(&replay, before)
        .into_iter()
        .find_map(|c| match c {
            Command::CookiesElsewhere { tab, req, .. } if tab == slept_id.into() => Some(req),
            _ => None,
        })
        .expect("sign-in page sent real CookiesElsewhere request");
    assert!(rt.state.pages.has_hint_question_req(hint_req));

    rt.update(|s, tx| assert!(s.sleep_tab(slept_id, tx.clock())));
    settle(&mut rt);
    assert!(asleep(&rt, slept_id.0));
    assert!(!rt.state.pages.has_hint_question_req(hint_req), "sleep_live_page purges pending hint_questions immediately");

    let slept_url = rt.state.b.tab(slept_id).unwrap().url.clone();
    let before_cmds = mark(&replay);
    deliver(&mut rt, &replay, Event::Url(slept_id.into(), "https://late-url.example/".into()));
    deliver(&mut rt, &replay, Event::CookiesElsewhere { tab: slept_id.into(), req: hint_req, jars: vec![1] });
    deliver(&mut rt, &replay, Event::Found { tab: slept_id.into(), count: 4, active: 1, last: true });
    deliver(&mut rt, &replay, Event::LinkStatus { tab: slept_id.into(), url: "https://stale-hover.example/".into(), pointer: None });

    assert_eq!(sent_since(&replay, before_cmds), vec![], "late slept-tab events must send zero commands");
    assert!(rt.state.visible_toast().is_none(), "late CookiesElsewhere must not post a sign-in hint toast");
    assert!(!rt.state.pages.has_hint_question_req(hint_req), "late CookiesElsewhere stays ignored after sleep purged hint_questions");
    assert!(rt.state.find.found.is_none(), "late Found must not populate find.found");
    assert!(rt.state.link_status.active.is_none());
    assert_eq!(rt.state.b.current().active, Some(active_id));
    assert_eq!(rt.state.b.tab(slept_id).unwrap().url, slept_url, "late Event::Url must not mutate a sleeping tab");
    assert!(asleep(&rt, slept_id.0));
    assert_state_invariants(&rt.state, "late-events-slept-tab");
}

/// Real in-flight `InspectSite` (`SitePermissions`/`SiteCookies`/`SiteStorage`/`SiteDataCleared`)
/// and `NavHistory` responses arriving after closing each tab WHILE its own panel is still open
/// must be ignored without reopening panels or sending commands.
#[test]
fn late_site_info_and_nav_history_responses_after_closing_panel_tab_are_ignored() {
    let (mut rt, replay) = awake(&["http://127.0.0.1:47183/site.html", "http://127.0.0.1:47183/nav.html", THIRD]);
    let (closed_site_id, closed_nav_id, active_id) = (TabId(3), TabId(4), TabId(5));

    // Close `closed_site_id` WHILE `site_info` is still open.
    select(&mut rt, closed_site_id.0);
    deliver(&mut rt, &replay, Event::Loading { tab: closed_site_id.into(), loading: false, back: false, forward: false, secure: true });
    let before_site = mark(&replay);
    rt.update(|s, tx| s.toggle_site_info(tx));
    settle(&mut rt);
    assert!(rt.state.site_info.as_ref().is_some_and(|i| i.tab == closed_site_id), "site_info open before close");
    let (site_req, site_origin) = sent_since(&replay, before_site)
        .into_iter()
        .find_map(|c| match c {
            Command::InspectSite { tab, origin, req, .. } if tab == closed_site_id.into() => Some((req, origin)),
            _ => None,
        })
        .expect("toggle_site_info sent real InspectSite request");
    rt.state.close(closed_site_id);
    rt.state.dismiss_toast();
    settle(&mut rt);
    assert!(rt.state.site_info.is_none(), "forget_tab closed site_info on tab close");

    // Close `closed_nav_id` WHILE `nav_history.open` is still open.
    select(&mut rt, closed_nav_id.0);
    deliver(&mut rt, &replay, Event::Loading { tab: closed_nav_id.into(), loading: false, back: true, forward: false, secure: true });
    let before_nav = mark(&replay);
    rt.update(|s, tx| lointain::nav_history::open(s, lointain::nav_history::NavDirection::Back, [0.0, 0.0, 20.0, 20.0], false, true, tx));
    settle(&mut rt);
    assert!(rt.state.nav_history.open.as_ref().is_some_and(|m| m.tab == closed_nav_id), "nav_history open before close");
    let nav_req = sent_since(&replay, before_nav)
        .into_iter()
        .find_map(|c| match c {
            Command::NavHistory { tab, req } if tab == closed_nav_id.into() => Some(req),
            _ => None,
        })
        .expect("nav_history::open sent real NavHistory request");
    rt.state.close(closed_nav_id);
    rt.state.dismiss_toast();
    settle(&mut rt);
    assert!(rt.state.nav_history.open.is_none(), "forget_tab closed nav_history on tab close");

    let before_cmds = mark(&replay);
    deliver(&mut rt, &replay, Event::SitePermissions { tab: closed_site_id.into(), origin: site_origin.clone(), req: site_req, permissions: Some(Default::default()), error: None });
    deliver(&mut rt, &replay, Event::SiteCookies { tab: closed_site_id.into(), origin: site_origin.clone(), req: site_req, count: Some(5) });
    deliver(&mut rt, &replay, Event::SiteStorage { tab: closed_site_id.into(), origin: site_origin.clone(), req: site_req, bytes: Some(1024) });
    deliver(&mut rt, &replay, Event::SiteDataCleared { tab: closed_site_id.into(), origin: site_origin, req: site_req, ok: true, cookies_deleted: Some(1), storage_cleared: true, error: None });
    deliver(&mut rt, &replay, Event::NavHistory { tab: closed_nav_id.into(), req: nav_req, current_index: 0, entries: vec![lointain_engine::NavHistoryEntry { id: 1, url: NEXT.into(), title: "Next".into() }] });

    assert_eq!(sent_since(&replay, before_cmds), vec![], "late panel responses must send zero commands");
    assert!(rt.state.site_info.is_none() && rt.state.nav_history.open.is_none());
    assert_eq!(rt.state.b.current().active, Some(active_id));
    assert!(rt.state.b.tab(closed_site_id).is_none() && rt.state.b.tab(closed_nav_id).is_none());
    assert_state_invariants(&rt.state, "late-panel-responses");
}

/// Real in-flight `Find` and `AskBusy` responses (plus unsolicited `LinkStatus`) arriving after
/// closing each tab while its find session / sleep query is in flight must be ignored cleanly.
#[test]
fn late_find_link_status_and_busy_responses_after_closing_tab_are_ignored() {
    let (mut rt, replay) = awake(&["http://127.0.0.1:47183/find-late.html", "http://127.0.0.1:47183/busy-late.html", THIRD]);
    let (closed_find_id, closed_busy_id, active_id) = (TabId(3), TabId(4), TabId(5));

    // Close `closed_find_id` WHILE Find is open with an in-flight `Command::Find`.
    select(&mut rt, closed_find_id.0);
    let before_find = mark(&replay);
    rt.update(|s, tx| {
        s.run(Action::FindInPage, tx);
        s.bar.query = rune::TextEdit::new("needle");
    });
    settle(&mut rt);
    assert!(sent_since(&replay, before_find).iter().any(|c| matches!(c, Command::Find { tab, text, .. } if *tab == closed_find_id.into() && text == "needle")));
    assert_eq!(rt.state.find.tab, Some(closed_find_id));
    rt.state.close(closed_find_id);
    rt.state.dismiss_toast();
    settle(&mut rt);
    assert_ne!(rt.state.find.tab, Some(closed_find_id), "forget_tab cleared find.tab on tab close");
    assert!(rt.state.find.found.is_none());

    // Close `closed_busy_id` while `sleep::poll`'s `Command::AskBusy` is in flight.
    select(&mut rt, active_id.0);
    let before_busy = mark(&replay);
    pass(&mut rt, 120.0 * MIN);
    let busy_req = sent_since(&replay, before_busy)
        .into_iter()
        .find_map(|c| match c {
            Command::AskBusy { tab, req } if tab == closed_busy_id.into() => Some(req),
            _ => None,
        })
        .expect("sleep::poll sent real AskBusy request for closed_busy_id");
    rt.state.close(closed_busy_id);
    rt.state.dismiss_toast();
    settle(&mut rt);

    let before_cmds = mark(&replay);
    deliver(&mut rt, &replay, Event::Found { tab: closed_find_id.into(), count: 7, active: 2, last: true });
    deliver(&mut rt, &replay, Event::LinkStatus { tab: closed_find_id.into(), url: "https://closed-hover.example/".into(), pointer: None });
    deliver(&mut rt, &replay, Event::Busy { tab: closed_busy_id.into(), req: busy_req, busy: false });

    assert_eq!(sent_since(&replay, before_cmds), vec![], "late find/busy/link-status responses must send zero commands");
    assert!(rt.state.find.found.is_none());
    assert!(rt.state.link_status.active.is_none());
    assert_eq!(rt.state.b.current().active, Some(active_id));
    assert!(rt.state.b.tab(closed_find_id).is_none() && rt.state.b.tab(closed_busy_id).is_none());
    assert_state_invariants(&rt.state, "late-find-and-busy-responses");
}
