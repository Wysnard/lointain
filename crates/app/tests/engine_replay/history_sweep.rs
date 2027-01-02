use super::*;
use lointain::history_expiry::HistoryExpiry;
use lointain::history_sweep::HistorySweeps;
use lointain::history_store::HistoryStore;
use lointain_core::commands::HistoryEntry;
use lointain_core::history::{ClearRange, EPOCH_TIMESTAMP_MIN};
use lointain_core::history_sweep::PAGE_URL;
use lointain_engine::PageKey;

// ---- clearing Chromium's own copy of the history (`history_sweep.rs`) ----------------------------

const PAGE: &str = "https://a.example/";
const OTHER: &str = "https://b.example/";

fn page(url: &str) -> HistoryEntry {
    HistoryEntry { url: url.into(), title: "A".into(), visits: 1, last: EPOCH_TIMESTAMP_MIN }
}

/// The app running, two pages in its history, and on disk a jar that was opened (1), one that
/// never was (2) and one let go (3).
fn live(tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (mut rt, replay) = app_with(vec![Step::Got(Event::Ready)], World::default(), |s| {
        for (jar, opened) in [(1, true), (2, false), (3, true)] {
            let dir = s.dir.join(format!("Profile/Jar-{jar}"));
            std::fs::create_dir_all(&dir).unwrap();
            if opened {
                std::fs::write(dir.join("History"), "").unwrap();
            }
        }
        s.jar_map.drop_jar(3);
        s.use_history(HistoryStore::in_memory(&[page(PAGE), page(OTHER)]));
        tweak(s);
    });
    settle(&mut rt);
    (rt, replay)
}

/// What the app asked of the sweeping page: the jar it opened in, the script it ran, its close.
fn asked(replay: &RefCell<Replay>) -> Vec<String> {
    replay
        .borrow()
        .sent
        .iter()
        .filter_map(|c| match c {
            Command::CreateTab { tab: PageKey::Sweeper, url, jar } => {
                assert_eq!(url, PAGE_URL);
                Some(format!("open {jar}"))
            }
            Command::Cdp { tab: PageKey::Sweeper, params, .. } => Some(params.clone()),
            Command::CloseTab(PageKey::Sweeper) => Some("close".into()),
            Command::Reload(PageKey::Sweeper) => Some("again".into()),
            _ => None,
        })
        .collect()
}

/// Chromium loads the page in the next profile, answers its script with `value`, and closes it.
fn answer(rt: &mut Runtime<State>, replay: &RefCell<Replay>, value: &str) {
    say(rt, replay, value);
    replay.borrow_mut().deliver(Event::Closed(PageKey::Sweeper));
    settle(rt);
}

/// Chromium loads the page and answers its script with `value`.
fn say(rt: &mut Runtime<State>, replay: &RefCell<Replay>, value: &str) {
    let tell = |rt: &mut Runtime<State>, e: Event| {
        replay.borrow_mut().deliver(e);
        settle(rt);
    };
    tell(rt, Event::Loading { tab: PageKey::Sweeper, loading: false, back: false, forward: false, secure: false });
    let id = replay.borrow().sent.iter().rev().find_map(|c| if let Command::Cdp { id, tab: PageKey::Sweeper, .. } = c { Some(*id) } else { None }).expect("the script runs once the page loaded");
    tell(rt, Event::CdpResult { id, tab: PageKey::Sweeper, ok: true, result: format!(r#"{{"result":{{"value":"{value}"}}}}"#) });
}

fn let_undo_go(rt: &mut Runtime<State>) {
    for _ in 0..8 {
        rt.frame(1.0);
    }
    assert!(rt.state.visible_toast().is_none(), "Undo's time is up: {:?}", rt.state.visible_toast());
}

fn left(rt: &Runtime<State>) -> bool {
    rt.state.dir.join("history-sweep.json").exists()
}

/// Clearing waits for its Undo, then goes through every profile that has a history, one after
/// another, opened this session or not; the note of it on disk goes last.
#[test]
fn a_cleared_history_goes_from_every_profile_once_undo_is_gone() {
    let (mut rt, replay) = live(|_| {});
    rt.update(|s, _| s.clear_history(ClearRange::All));
    settle(&mut rt);
    assert!(asked(&replay).is_empty(), "nothing goes while Undo can bring it back");
    assert!(left(&rt), "but it is written down: a quit now leaves it for the next start");
    let_undo_go(&mut rt);
    assert_eq!(asked(&replay), ["open 1"], "one profile at a time");
    answer(&mut rt, &replay, "swept");
    assert!(left(&rt), "not done yet");
    answer(&mut rt, &replay, "swept");
    let asked = asked(&replay);
    assert_eq!((asked.len(), asked[0].as_str(), asked[2].as_str(), asked[3].as_str(), asked[5].as_str()), (6, "open 1", "close", "open 0", "close"));
    assert!(asked[1].contains("deleteRange") && asked[1] == asked[4], "the same for each: {asked:?}");
    assert!(!left(&rt) && rt.state.history_sweeps.is_empty());
}

#[test]
fn undo_leaves_chromiums_copy_alone() {
    let (mut rt, replay) = live(|_| {});
    rt.update(|s, _| s.remove_history_urls(vec![PAGE.into()]));
    settle(&mut rt);
    click_key(&mut rt, "toast-action");
    let_undo_go(&mut rt);
    assert_eq!(rt.state.history.len(), 2);
    assert!(asked(&replay).is_empty() && !left(&rt));
}

/// Quit with Undo still on offer: the next start does it, and a page a second removal took over
/// from does not wait for the second one's Undo.
#[test]
fn a_quit_leaves_the_rest_to_the_next_start_and_a_newer_removal_ends_the_wait() {
    let (mut rt, replay) = live(|s| {
        std::fs::write(s.dir.join("history-sweep.json"), r#"[{"urls":["https://before-quit.example/"]}]"#).unwrap();
        s.history_sweeps = HistorySweeps::read(&s.dir);
    });
    answer(&mut rt, &replay, "swept");
    answer(&mut rt, &replay, "swept");
    assert!(asked(&replay)[1].contains("https://before-quit.example/") && !left(&rt));

    rt.update(|s, _| {
        s.remove_history_urls(vec![PAGE.into()]);
        s.remove_history_urls(vec![OTHER.into()]);
    });
    settle(&mut rt);
    answer(&mut rt, &replay, "swept");
    answer(&mut rt, &replay, "swept");
    let script = asked(&replay)[7].clone();
    assert!(script.contains(PAGE) && !script.contains("b.example"), "only the first is past its Undo: {script}");
    assert!(left(&rt), "the second still waits");
}

/// A profile that cannot be cleared stops neither the others nor a later try, and is said.
#[test]
fn a_profile_that_fails_is_said_and_kept_for_the_next_start() {
    let (mut rt, replay) = live(|_| {});
    rt.update(|s, _| s.remove_history_urls(vec![PAGE.into()]));
    let_undo_go(&mut rt);
    answer(&mut rt, &replay, "");
    answer(&mut rt, &replay, "swept");
    assert_eq!(asked(&replay).iter().filter(|a| a.starts_with("open")).count(), 2, "the other profile is still cleared, and nothing loops");
    assert!(left(&rt), "kept for the next start");
    assert!(rt.state.visible_toast().is_some_and(|t| t.message.contains("could not be deleted")));
}

/// At start a profile may not have loaded the extension when the page opens: it is loaded again
/// until it has, and a profile that never does ends the tries.
#[test]
fn a_page_opened_too_early_is_loaded_again() {
    let (mut rt, replay) = live(|_| {});
    rt.update(|s, _| s.remove_history_urls(vec![PAGE.into()]));
    let_undo_go(&mut rt);
    say(&mut rt, &replay, "early");
    answer(&mut rt, &replay, "swept");
    let (first, script) = (asked(&replay), asked(&replay)[1].clone());
    assert_eq!(first, ["open 1", &script, "again", &script, "close", "open 0"]);
    for _ in 0..40 {
        if asked(&replay).last().is_some_and(|a| a == "close") {
            break;
        }
        say(&mut rt, &replay, "early");
    }
    assert_eq!(asked(&replay).iter().filter(|a| *a == "again").count(), 31);
    assert_eq!(asked(&replay).last().unwrap(), "close", "it gives up");
    replay.borrow_mut().deliver(Event::Closed(PageKey::Sweeper));
    settle(&mut rt);
    assert!(left(&rt), "for the next start to do");
}

/// Clearing everything deletes the damaged databases set aside, which may hold old addresses, but
/// not before Undo is gone: a quit meanwhile leaves that to the next start too. Clearing less, or
/// an Undo, leaves them alone.
#[test]
fn damaged_databases_go_with_everything_once_undo_is_gone() {
    let aside = |rt: &Runtime<State>| std::fs::read_dir(&rt.state.dir).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("history.broken-")).count();
    let damaged = |s: &mut State| {
        for f in ["history.broken-1.db", "history.broken-1.db-wal", "history.broken-22.db"] {
            std::fs::write(s.dir.join(f), PAGE).unwrap();
        }
    };
    let (mut rt, _replay) = live(damaged);
    rt.update(|s, _| s.clear_history(ClearRange::Today));
    let_undo_go(&mut rt);
    assert_eq!(aside(&rt), 3, "a range is not everything");
    rt.update(|s, _| s.clear_history(ClearRange::All));
    settle(&mut rt);
    rt.update(|s, _| s.undo_move());
    let_undo_go(&mut rt);
    assert_eq!((aside(&rt), rt.state.history.len()), (3, 2), "Undo kept everything");
    rt.update(|s, _| s.clear_history(ClearRange::All));
    settle(&mut rt);
    assert_eq!(aside(&rt), 3, "Undo is still on offer");
    let written = std::fs::read(rt.state.dir.join("history-sweep.json")).unwrap();
    let_undo_go(&mut rt);
    assert_eq!(aside(&rt), 0);

    let (rt, _replay) = live(|s| {
        damaged(s);
        std::fs::write(s.dir.join("history-sweep.json"), &written).unwrap();
        s.history_sweeps = HistorySweeps::read(&s.dir);
    });
    assert_eq!(aside(&rt), 0, "the next start does what a quit left");
    assert!(!std::fs::read_to_string(rt.state.dir.join("history-sweep.json")).unwrap().contains("\"set_aside\":true"), "once");
}

// ---- visits past their time (`history_expiry.rs`) ------------------------------------------------

const DAY: u64 = 86_400;
const NOW: u64 = 1_797_130_000;

fn visited(url: &str, days_ago: u64) -> HistoryEntry {
    HistoryEntry { last: NOW - days_ago * DAY, ..page(url) }
}

/// The app started at [`NOW`] with `keep_days` read from config.toml, and pages last visited 400,
/// 100 and 10 days ago.
fn keeping(keep_days: Option<u32>, tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    live(|s| {
        let _ = s.set_setting("history.keep_days", lointain_core::config_edit::TomlValue::Int(keep_days.unwrap_or(365)));
        s.history_ui.fixed_clock = Some((NOW, 0));
        s.use_history(HistoryStore::in_memory(&[visited("https://400.example/", 400), visited("https://100.example/", 100), visited("https://10.example/", 10)]));
        s.history_expiry = HistoryExpiry::start(keep_days);
        tweak(s);
    })
}

/// Lets `awake` seconds pass on the app clock and `calendar` on the Mac's.
fn pass(rt: &mut Runtime<State>, awake: u64, calendar: u64) {
    rt.update(|s, _| s.history_ui.fixed_clock = s.history_ui.fixed_clock.map(|(now, zone)| (now + calendar, zone)));
    rt.frame(awake as f64);
    settle(rt);
}

/// The pages left, in the list and in the database alike.
fn kept(rt: &Runtime<State>) -> Vec<String> {
    assert!(rt.state.check_history().is_empty(), "the list and the database differ: {:?}", rt.state.check_history());
    rt.state.history.iter().map(|h| h.url.trim_start_matches("https://").trim_end_matches(".example/").to_string()).collect()
}

/// At start, then once a day by the calendar, also of a Mac that slept through most of it. A limit
/// written to config.toml while the browser runs waits a day, and one on the way to another
/// deletes nothing. At 90 days and more Chromium is asked for nothing: it forgets by itself.
#[test]
fn old_visits_go_at_start_and_once_a_day_and_a_new_limit_waits_a_day() {
    let (mut rt, replay) = keeping(Some(365), |_| {});
    assert_eq!(kept(&rt), ["100", "10"], "at start");
    let write = |rt: &mut Runtime<State>, text: &str| {
        std::fs::write(rt.state.dir.join("config.toml"), text).unwrap();
        rt.update(|s, _| s.reload_files = true);
        settle(rt);
    };
    pass(&mut rt, 20 * 3_600, 20 * 3_600);
    write(&mut rt, "[history]\nkeep_days = 1\n");
    write(&mut rt, "[history]\nkeep_days = \"90 days\"\n");
    assert_eq!(rt.state.config().history.keep_days, 1, "a value that cannot be read changes nothing");
    pass(&mut rt, 5 * 3_600, 5 * 3_600);
    assert_eq!(kept(&rt), ["100", "10"], "a day since the last time, not since the change");
    write(&mut rt, "[history]\nkeep_days = 90\n");
    pass(&mut rt, 23 * 3_600, 23 * 3_600);
    assert_eq!(kept(&rt).len(), 2);
    pass(&mut rt, 3_601, 3_601);
    assert_eq!(kept(&rt), ["10"], "90 days, not the 1 on the way");
    // An hour awake, 85 days asleep.
    pass(&mut rt, 3_601, 85 * DAY);
    assert!(kept(&rt).is_empty());
    assert!(asked(&replay).is_empty() && !left(&rt), "nothing for Chromium");
}

/// 0 is forever. A config.toml that cannot be read at start deletes nothing by the default; once
/// it can be, its limit waits a day as any new one.
#[test]
fn forever_and_a_file_that_cannot_be_read_delete_nothing() {
    let (mut rt, _) = keeping(Some(0), |_| {});
    pass(&mut rt, 2 * DAY, 2 * DAY);
    assert_eq!(kept(&rt).len(), 3);

    let (mut rt, _) = keeping(None, |_| {});
    pass(&mut rt, 2 * DAY, 2 * DAY);
    assert_eq!(kept(&rt).len(), 3);
    std::fs::write(rt.state.dir.join("config.toml"), "").unwrap();
    rt.update(|s, _| s.reload_files = true);
    settle(&mut rt);
    assert_eq!(kept(&rt).len(), 3);
    pass(&mut rt, DAY + 1, DAY + 1);
    assert_eq!(kept(&rt).len(), 2);
}

/// Nothing goes while an Undo could bring history back: a minute later.
#[test]
fn an_expiry_waits_for_an_undo_on_offer() {
    let (mut rt, _) = keeping(Some(120), |_| {});
    rt.update(|s, _| s.remove_history_urls(vec!["https://10.example/".into()]));
    rt.update(|s, _| { s.toast.set_hovered(true); });
    pass(&mut rt, DAY, 100 * DAY);
    assert!(rt.state.toast.offers_undo());
    assert_eq!(kept(&rt), ["100"], "it waits");
    rt.update(|s, _| s.undo_move());
    settle(&mut rt);
    assert_eq!(kept(&rt), ["100", "10"]);
    pass(&mut rt, 61, 61);
    assert_eq!(kept(&rt), ["10"]);
}

/// Below 90 days Chromium's own copy loses what is past its time too, by time only, in every
/// profile; once a day, however often the browser starts; and a run that failed is made again.
#[test]
fn below_90_days_chromiums_copy_goes_too_once_a_day() {
    let (mut rt, replay) = keeping(Some(89), |_| {});
    assert_eq!(kept(&rt), ["10"]);
    answer(&mut rt, &replay, "swept");
    answer(&mut rt, &replay, "swept");
    let sent = asked(&replay);
    let range = format!(r#"{{\"urls\":[],\"range\":[0,{}]"#, NOW - 89 * DAY);
    assert!(sent.len() == 6 && sent[1].contains(&range) && sent[4].contains(&range), "{sent:?}");
    assert!(!left(&rt));
    let last = std::fs::read(rt.state.dir.join("history-sweep.last")).unwrap();

    let again = |later: u64, waiting: &'static str| {
        let last = last.clone();
        keeping(Some(89), move |s| {
            std::fs::write(s.dir.join("history-sweep.last"), last).unwrap();
            std::fs::write(s.dir.join("history-sweep.json"), waiting).unwrap();
            s.history_sweeps = HistorySweeps::read(&s.dir);
            s.history_ui.fixed_clock = Some((NOW + later, 0));
        })
    };
    let (rt, replay) = again(DAY - 1, "[]");
    assert_eq!(kept(&rt), ["10"], "Lointain's own goes at every start");
    assert!(asked(&replay).is_empty(), "Chromium's went today");

    let (mut rt, replay) = again(DAY, "[]");
    answer(&mut rt, &replay, "");
    answer(&mut rt, &replay, "swept");
    assert!(left(&rt), "one profile failed");
    pass(&mut rt, DAY, DAY);
    assert_eq!(std::fs::read_to_string(rt.state.dir.join("history-sweep.json")).unwrap().matches("range").count(), 1, "the next day's takes its place");
}

// ---- saved favicons (`favicons/<host>.rgba` & `State::host_icons`) -------------------------------

fn seed_icon(s: &mut State, host: &str) {
    let rgba = vec![255u8; 16];
    lointain::files::save_icon(&s.dir, host, 2, 2, &rgba);
    s.host_icons.insert(host.into(), rune::Pixels::from_rgba(2, 2, rgba));
}

fn has_icon(rt: &Runtime<State>, host: &str) -> (bool, bool) {
    (rt.state.dir.join(format!("favicons/{host}.rgba")).exists(), rt.state.host_icons.contains_key(host))
}

/// Removing or clearing history prunes `favicons/<host>.rgba` on disk and `State::host_icons` in
/// memory once Undo is gone, while keeping icons for remaining history, bookmarks, open/pinned
/// tabs (including a pinned tab's `saved_url`), and archived Spaces; quitting during Undo prunes
/// at the next start; deleting an archived Space prunes its now-orphaned icons too.
#[test]
fn cleared_history_prunes_orphaned_favicons_after_undo_and_keeps_active_tabs() {
    let mut archived_id = None;
    let (mut rt, _replay) = live(|s| {
        let sp = s.b.active_space;
        // Open regular tab.
        let _ = s.b.new_tab(sp, "https://open.example/page");
        // Pinned tab that navigated away from its saved_url.
        let pin = s.b.new_tab(sp, "https://pinned.example/home").unwrap();
        let _ = s.b.pin(pin);
        if let Some(t) = s.b.tab_mut(pin) {
            t.url = "https://away.example/article".into();
        }
        // Archived Space with a tab.
        let side = s.b.new_space("Side");
        let _ = s.b.new_tab(side, "https://archived.example/");
        archived_id = s.b.archive_space(side, NOW).ok().map(|(id, _, _)| id);

        let bookmark = HistoryEntry { url: "https://bookmark.example/".into(), title: "B".into(), visits: 1, last: 1 };
        s.use_history(HistoryStore::in_memory(&[page(PAGE), page(OTHER), bookmark]));
        for host in ["a.example", "b.example", "open.example", "pinned.example", "away.example", "archived.example", "bookmark.example"] {
            seed_icon(s, host);
        }
    });

    // Single-URL removal: Undo keeps the icon; letting Undo expire prunes it.
    rt.update(|s, _| s.remove_history_urls(vec![PAGE.into()]));
    settle(&mut rt);
    assert_eq!(has_icon(&rt, "a.example"), (true, true), "kept while Undo is on offer");
    rt.update(|s, _| s.undo_move());
    let_undo_go(&mut rt);
    assert_eq!(has_icon(&rt, "a.example"), (true, true), "Undo kept the icon");

    rt.update(|s, _| s.remove_history_urls(vec![PAGE.into()]));
    let_undo_go(&mut rt);
    assert_eq!(has_icon(&rt, "a.example"), (false, false), "removed site's icon is pruned from disk and memory");
    assert_eq!(has_icon(&rt, "b.example"), (true, true), "other history site's icon stays");

    // Clear all: remaining history & bookmark icons go, active/pinned/archived tab icons stay.
    rt.update(|s, _| s.clear_history(ClearRange::All));
    settle(&mut rt);
    assert_eq!(has_icon(&rt, "b.example"), (true, true), "kept while Undo is on offer");
    let written = std::fs::read(rt.state.dir.join("history-sweep.json")).unwrap();
    let_undo_go(&mut rt);
    assert_eq!(has_icon(&rt, "b.example"), (false, false));
    assert_eq!(has_icon(&rt, "bookmark.example"), (false, false));
    assert_eq!(has_icon(&rt, "open.example"), (true, true), "open tab keeps its icon");
    assert_eq!(has_icon(&rt, "pinned.example"), (true, true), "pinned tab's saved_url keeps its icon");
    assert_eq!(has_icon(&rt, "away.example"), (true, true), "pinned tab's current url keeps its icon");
    assert_eq!(has_icon(&rt, "archived.example"), (true, true), "archived Space keeps its icon");

    // Deleting the archived Space prunes its now-orphaned icon.
    rt.update(|s, _| {
        assert!(s.delete_archived_space(archived_id.unwrap()));
    });
    settle(&mut rt);
    assert_eq!(has_icon(&rt, "archived.example"), (false, false), "deleted archived Space's icon is pruned");

    // Quit during Undo: next start reads history-sweep.json and prunes orphaned icons.
    let (rt, _replay) = live(|s| {
        s.use_history(HistoryStore::in_memory(&[]));
        seed_icon(s, "stale.example");
        std::fs::write(s.dir.join("history-sweep.json"), &written).unwrap();
        s.history_sweeps = HistorySweeps::read(&s.dir);
    });
    assert_eq!(has_icon(&rt, "stale.example"), (false, false), "next start prunes what a quit during Undo left");
}

/// Expiring old visits prunes orphaned favicons even when `keep_days >= 90` (where Chromium is not
/// swept), while preserving icons for non-expired history and still-open tabs.
#[test]
fn expired_history_prunes_orphaned_favicons_even_above_90_days() {
    let (rt, _replay) = keeping(Some(365), |s| {
        let sp = s.b.active_space;
        let _ = s.b.new_tab(sp, "https://kept.example/");
        s.use_history(HistoryStore::in_memory(&[
            visited("https://400.example/", 400),
            visited("https://kept.example/", 400),
            visited("https://100.example/", 100),
            visited("https://10.example/", 10),
        ]));
        for host in ["400.example", "kept.example", "100.example", "10.example"] {
            seed_icon(s, host);
        }
    });
    assert_eq!(has_icon(&rt, "400.example"), (false, false), "expired host's icon is pruned");
    assert_eq!(has_icon(&rt, "kept.example"), (true, true), "open tab keeps its icon even when its visit expired");
    assert_eq!(has_icon(&rt, "100.example"), (true, true));
    assert_eq!(has_icon(&rt, "10.example"), (true, true));
}
