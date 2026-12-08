//! The Rune side of the engine seam, headless: the whole Lointain UI (its keymap, command bar,
//! poll loop and sidebar) driven by keys, with Chromium played back from a trace. No window
//! opens and no Chromium starts.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use lointain::state::State;
use lointain_core::Browser;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::TabId;
use lointain_engine::seam::{Host, Replay, Step, World, read_trace};
use lointain_engine::{Command, Event};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

fn trace(name: &str) -> Vec<Step> {
    read_trace(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/traces").join(name)).unwrap()
}

/// A first run (default config, no session, default keys), as the live app starts, whose
/// engine is the given trace.
fn app(steps: Vec<Step>) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    app_with(steps, World::default(), |_| {})
}

/// [`app`] with the on-the-spot answers set (focus, the window's frame) and the state changed
/// before the first frame (a saved window place, an extension).
fn app_with(steps: Vec<Step>, world: World, tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    replay.borrow_mut().world = world;
    let mut s = State::with(std::env::temp_dir().join("lointain-engine-replay"), Config::default(), Theme::default_dark(), Browser::first_run(&Config::default().spaces), vec![], Default::default(), engine);
    s.set_keymap(Default::default());
    s.bar_inline = true; // the bar draws in the main window, as in headless snapshots
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    (rt, replay)
}

/// A recorded trace with more commands the app must send at its end, which Chromium is not
/// asked to answer (they open a dialog or a window, or need an extension: app side only).
fn then_sent(name: &str, more: &[Command]) -> Vec<Step> {
    let mut steps = trace(name);
    steps.extend(more.iter().cloned().map(Step::Sent));
    steps
}

/// The checks every flow ends with: the app sent exactly the trace's commands, all of them.
/// (`LOINTAIN_REPLAY_SCRIPT=<dir>` writes what it sent, per test: see `seam::SharedReplay`.)
fn played_to_the_end(replay: &RefCell<Replay>, _name: &str) {
    let r = replay.borrow();
    assert!(r.mismatches.is_empty(), "the app went off script: {:#?}\nsent: {:#?}", r.mismatches, r.sent);
    assert!(r.finished(), "the trace was not played to its end; next expected: {:?}", r.expected());
}

fn key(rt: &mut Runtime<State>, key: Key, cmd: bool) {
    rt.key(KeyEvent { key, mods: Mods { cmd, ..Default::default() } });
    rt.frame(1.0 / 60.0);
}

/// Frames until the replay has nothing left to deliver (a few are enough: each poll drains all).
fn settle(rt: &mut Runtime<State>) {
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
}

fn texts(rt: &Runtime<State>) -> Vec<String> {
    rt.elements().into_iter().filter_map(|e| e.text).collect()
}

/// The texts drawn inside the sidebar row of a tab (the element keyed `tab-<id>`).
fn tab_row_texts(rt: &Runtime<State>, id: u64) -> Vec<String> {
    texts_in(rt, &format!("tab-{id}"))
}

/// The texts drawn inside the element with this key.
fn texts_in(rt: &Runtime<State>, key: &str) -> Vec<String> {
    let all = rt.elements();
    let Some(row) = all.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting) else { return vec![] };
    let [x, y, w, h] = row.rect;
    let inside = |r: [f32; 4]| r[0] >= x && r[1] >= y && r[0] + r[2] <= x + w + 0.5 && r[1] + r[3] <= y + h + 0.5;
    all.iter().filter(|e| !e.exiting && inside(e.rect)).filter_map(|e| e.text.clone()).collect()
}

/// The page in open-page.jsonl: a live https page, for the lock.
const TAB: u64 = 3;
const TITLE: &str = "The GNU Operating System and the Free Software Movement";
/// The fixed pages the other traces visit (crates/app/tests/pages, served by check-traces.sh).
const HOME: &str = "127.0.0.1:47183/home.html";
const NEXT: &str = "127.0.0.1:47183/next.html";

/// ⌘T, type an address, Enter: the flow every test here plays.
fn open_from_bar(rt: &mut Runtime<State>, address: &str) {
    settle(rt); // Ready arrives
    key(rt, Key::Command('t'), true);
    assert!(rt.state.bar.open, "⌘T opens the command bar");
    for c in address.chars() {
        key(rt, Key::Text(c.to_string()), false);
    }
    assert_eq!(rt.state.bar.query.text, address, "typing reaches the bar's field");
    key(rt, Key::Enter, false);
    settle(rt);
}

#[test]
fn open_a_page_and_get_its_title() {
    let (mut rt, replay) = app(trace("open-page.jsonl"));
    open_from_bar(&mut rt, "www.gnu.org");
    played_to_the_end(&replay, "open-page");
    // Settings went to this test's engine, not to the real one (the engine is set before any).
    assert!(replay.borrow().host.iter().any(|h| matches!(h, Host::PageKeys(t) if !t.is_empty())), "keys.toml's page table reached the replay");
    assert!(!rt.state.bar.open, "Enter closes the bar");
    assert_eq!(rt.state.b.tab(TabId(TAB)).map(|t| t.title.as_str()), Some(TITLE));
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == TITLE), "the tab's sidebar row shows the page's title; it shows {row:?}");
    // LOINTAIN_REPLAY_SHOT=<file.png> saves the sidebar as the replay left it, to look at.
    if let Some(path) = std::env::var_os("LOINTAIN_REPLAY_SHOT") {
        let (w, h, mut rgba) = rt.capture_subtree_pixels("sidebar").unwrap().to_rgba().unwrap();
        // The sidebar draws on the window's frame colour: put it back under the capture, so the
        // picture reads as it does in the app (not light text on a transparent background).
        let frame = lointain_core::theme::parse_hex(&rt.state.theme.colors.frame).unwrap_or([0.1, 0.1, 0.1, 1.0]).map(|c| (c * 255.0).round());
        for px in rgba.as_chunks_mut::<4>().0 {
            let a = px[3] as f32 / 255.0;
            for i in 0..3 {
                px[i] = (px[i] as f32 * a + frame[i] * (1.0 - a)).round().min(255.0) as u8; // straight alpha
            }
            px[3] = 255;
        }
        let mut enc = png::Encoder::new(std::fs::File::create(path).unwrap(), w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&rgba).unwrap();
    }
}

/// Proof the test can fail: the same flow against a trace whose page title differs must not
/// show the recorded one.
#[test]
fn a_different_title_in_the_trace_shows_that_title() {
    let mut steps = trace("open-page.jsonl");
    for s in &mut steps {
        if let Step::Got(Event::Title(_, t)) = s {
            *t = "Something Else".into();
        }
    }
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "www.gnu.org");
    assert!(replay.borrow().mismatches.is_empty());
    assert!(!texts(&rt).iter().any(|t| t == TITLE), "a title the trace never sent is on screen");
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == "Something Else"), "{row:?}");
}

/// Proof the test can fail: when the app sends a command the trace does not expect next (here
/// another address), the replay says where it went off script and releases nothing.
#[test]
fn a_command_the_trace_does_not_expect_is_caught() {
    let (mut rt, replay) = app(trace("open-page.jsonl"));
    open_from_bar(&mut rt, "www.fsf.org");
    let r = replay.borrow();
    // The wrong tab is created, then given focus: both off script, the first one named.
    assert_eq!(r.mismatches.len(), 2, "sent: {:#?}", r.sent);
    assert!(matches!(&r.mismatches[0].got, Command::CreateTab { url, .. } if url.contains("www.fsf.org")));
    assert_eq!(r.mismatches[1].got, Command::FocusPage(TAB));
    assert!(!r.finished());
    assert!(!texts(&rt).iter().any(|t| t == TITLE), "no answer was played for the wrong command");
}

/// Find in page against Chromium's recorded answers: ⌘F, type, Enter for the next match, Esc.
#[test]
fn find_in_page_shows_chromiums_count_and_steps() {
    use lointain::find::Found;
    let (mut rt, replay) = app(trace("find.jsonl"));
    open_from_bar(&mut rt, HOME);
    key(&mut rt, Key::Command('f'), true);
    assert_eq!(rt.state.bar.mode, lointain::state::BarMode::Find, "⌘F opens find");
    for c in "orbit".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    settle(&mut rt);
    assert_eq!(rt.state.find.found, Some(Found { count: 3, active: 0 }));
    let pill = texts_in(&rt, "find");
    assert!(pill.iter().any(|t| t == "1 of 3"), "the find pill shows Chromium's count; it shows {pill:?}");
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.find.found, Some(Found { count: 3, active: 1 }), "Enter asks for the next match");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.bar.open, "Esc closes find");
    assert_eq!(rt.state.find.found, None);
    played_to_the_end(&replay, "find");
}

/// Click the element with this accessibility label, as a person would.
fn click_label(rt: &mut Runtime<State>, label: &str) {
    let r = rt.elements().into_iter().find(|e| e.label.as_deref() == Some(label) && !e.exiting).unwrap_or_else(|| panic!("nothing labelled {label:?} on screen")).rect;
    let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

/// Opens the command bar, types, and picks the first row.
fn run_from_bar(rt: &mut Runtime<State>, words: &str) {
    key(rt, Key::Command('t'), true);
    for c in words.chars() {
        key(rt, Key::Text(c.to_string()), false);
    }
    key(rt, Key::Enter, false);
    settle(rt);
}

/// Edit the address (⌘L), back, forward, reload and close, against Chromium's recorded answers.
#[test]
fn navigate_back_forward_reload_close() {
    let (mut rt, replay) = app(trace("navigate.jsonl"));
    open_from_bar(&mut rt, HOME);
    key(&mut rt, Key::Command('l'), true);
    assert_eq!(rt.state.bar.query.text, format!("http://{HOME}"), "⌘L starts from the page's address");
    for c in NEXT.chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    let title = |rt: &Runtime<State>| rt.state.b.tab(TabId(TAB)).map(|t| (t.url.clone(), t.title.clone()));
    assert_eq!(title(&rt), Some((format!("http://{NEXT}"), "Lointain test next".into())));
    assert!(rt.state.nav.get(&TabId(TAB)).is_some_and(|n| n.back && !n.forward), "Chromium says there is a page to go back to");
    key(&mut rt, Key::Command('['), true);
    settle(&mut rt);
    assert_eq!(title(&rt), Some((format!("http://{HOME}"), "Lointain test home".into())), "back");
    key(&mut rt, Key::Command(']'), true);
    settle(&mut rt);
    assert_eq!(title(&rt), Some((format!("http://{NEXT}"), "Lointain test next".into())), "forward");
    key(&mut rt, Key::Command('r'), true);
    settle(&mut rt);
    key(&mut rt, Key::Command('w'), true);
    settle(&mut rt);
    assert!(rt.state.b.tab(TabId(TAB)).is_none(), "⌘W closes the tab");
    played_to_the_end(&replay, "navigate");
}

/// Zoom from the command bar, against Chromium's recorded answers (Chromium sends none).
#[test]
fn zoom_from_the_bar() {
    let (mut rt, replay) = app(trace("zoom.jsonl"));
    open_from_bar(&mut rt, HOME);
    run_from_bar(&mut rt, "zoom in");
    run_from_bar(&mut rt, "zoom out");
    run_from_bar(&mut rt, "actual size");
    played_to_the_end(&replay, "zoom");
}

/// Print and the developer tools open a dialog or a window, so Chromium is not asked: the app
/// side only.
#[test]
fn print_and_dev_tools_reach_the_page() {
    let steps = then_sent("open-page.jsonl", &[Command::ClosePopover, Command::FocusPage(TAB), Command::Print(TAB), Command::ClosePopover, Command::FocusPage(TAB), Command::DevTools(TAB)]);
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "www.gnu.org");
    run_from_bar(&mut rt, "print");
    run_from_bar(&mut rt, "developer tools");
    played_to_the_end(&replay, "print-dev-tools");
}

/// The lock: a page Chromium calls secure shows no warning; the same flow on an insecure page
/// says "Not secure" in the address pill.
#[test]
fn the_address_says_not_secure_only_when_chromium_does() {
    let (mut rt, replay) = app(trace("open-page.jsonl"));
    open_from_bar(&mut rt, "www.gnu.org");
    played_to_the_end(&replay, "open-page");
    assert_eq!(rt.state.secure.get(&TabId(TAB)), Some(&true));
    assert!(!texts(&rt).iter().any(|t| t == "Not secure"), "a secure page is marked not secure");

    let mut steps = trace("open-page.jsonl");
    for s in &mut steps {
        if let Step::Got(Event::Loading { secure, .. }) = s {
            *secure = false;
        }
    }
    let (mut rt, _) = app(steps);
    open_from_bar(&mut rt, "www.gnu.org");
    assert!(texts(&rt).iter().any(|t| t == "Not secure"), "an insecure page is not marked");
}

/// The page window sits exactly inside the page card, and follows it when the sidebar hides.
#[test]
fn the_page_window_sits_on_the_card() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let steps = then_sent("open-page.jsonl", &[]);
    let (mut rt, replay) = app_with(steps, world, |_| {});
    open_from_bar(&mut rt, "www.gnu.org");
    let shown = |r: &RefCell<Replay>| r.borrow().host.iter().rev().find_map(|h| if let Host::Show(t, rect) = h { Some((*t, *rect)) } else { None });
    let slot = rt.state.slot.expect("the view laid out a page card");
    let inset = |s: [f32; 4]| [s[0] + 1.0, s[1] + 1.0, s[2] - 2.0, s[3] - 2.0].map(|v| v as f64);
    assert_eq!(shown(&replay), Some((Some(TAB), inset(slot))), "the page is shown inside the card's 1 pt edge");
    let with_sidebar = shown(&replay).unwrap().1;
    key(&mut rt, Key::Command('s'), true);
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
    let without = shown(&replay).unwrap().1;
    assert!(without[0] < with_sidebar[0] && without[2] > with_sidebar[2], "hiding the sidebar widens the page: {with_sidebar:?} -> {without:?}");
    let card = inset(rt.state.slot.unwrap());
    assert!(without.iter().zip(card).all(|(a, b)| (a - b).abs() < 0.05), "and it still sits on the card: {without:?} vs {card:?}");
    played_to_the_end(&replay, "open-page");
}

/// A saved window place comes back as it was when it fits a screen, and onto a screen when the
/// display it was on is gone.
#[test]
fn the_window_comes_back_where_it_was() {
    use lointain_core::window::Saved;
    let screen = [0.0, 25.0, 1440.0, 875.0];
    for (saved, on_screen) in [([140.0, 120.0, 1100.0, 720.0], true), ([-6000.0, 200.0, 1400.0, 870.0], false)] {
        let world = World { window_frame: Some([0.0, 25.0, 1320.0, 860.0]), screens: vec![screen], ..World::default() };
        let (_rt, replay) = app_with(trace("open-page.jsonl"), world, |s| s.saved_window = Some(Saved::from_rect(saved)));
        let placed = replay.borrow().host.iter().find_map(|h| if let Host::SetWindowFrame(r) = h { Some(*r) } else { None }).expect("the saved place is applied");
        if on_screen {
            assert_eq!(placed, saved);
        } else {
            let [x, y, w, h] = placed;
            assert!(x >= screen[0] && y >= screen[1] && x + w <= screen[0] + screen[2] && y + h <= screen[1] + screen[3], "{placed:?} is not on {screen:?}");
        }
    }
}

/// The bar covers the page, so a page taking focus while it is open is Chromium grabbing it for
/// a load: the bar takes it back while Lointain is the active app, and closes when the person
/// went to another app.
#[test]
fn the_bar_closes_only_when_another_app_took_focus() {
    for active in [true, false] {
        let more: &[Command] = if active { &[Command::ClosePopover] } else { &[Command::ClosePopover, Command::FocusPage(TAB)] };
        let world = World { app_active: active, key_page: Some(TAB), ..World::default() };
        let (mut rt, replay) = app_with(then_sent("open-page.jsonl", more), world, |_| {});
        open_from_bar(&mut rt, "www.gnu.org");
        key(&mut rt, Key::Command('t'), true);
        replay.borrow_mut().deliver(Event::PageFocused(TAB));
        settle(&mut rt); // 10 frames: past the bar's 60 ms grace on the app clock, not the wall clock
        assert_eq!(rt.state.bar.open, active, "app active={active}");
        played_to_the_end(&replay, "bar-focus");
    }
}

/// An extension's popup opens over the page from the bar, and is forgotten when Chromium says
/// it closed. Chromium is not asked (no extension is loaded in the trace check).
#[test]
fn an_extension_popup_opens_over_the_page() {
    let id = "abcdefghijklmnopabcdefghijklmnop";
    let url = format!("chrome-extension://{id}/popup.html");
    let steps = then_sent("open-page.jsonl", &[Command::ClosePopover, Command::FocusPage(TAB), Command::OpenPopover { tab: TAB, url: url.clone() }]);
    let ext = lointain::extensions::Extension { id: id.into(), name: "Hello Popup".into(), page: Some("popup.html".into()), popup: true, icon: None };
    let (mut rt, replay) = app_with(steps, World::default(), |s| s.extensions = vec![ext]);
    open_from_bar(&mut rt, "www.gnu.org");
    run_from_bar(&mut rt, "hello popup");
    assert_eq!(rt.state.popover.as_deref(), Some(id), "the popup is open over tab {TAB}");
    replay.borrow_mut().deliver(Event::PopoverClosed);
    settle(&mut rt);
    assert_eq!(rt.state.popover, None);
    played_to_the_end(&replay, "popover");
}

/// A download shows in the sidebar as Chromium reports it, and its button cancels it.
#[test]
fn a_download_shows_and_cancels() {
    use lointain_engine::{Download, DownloadState};
    let (mut rt, replay) = app(then_sent("open-page.jsonl", &[Command::CancelDownload(7)]));
    open_from_bar(&mut rt, "www.gnu.org");
    let d = Download { id: 7, name: "Quarterly report.zip".into(), path: "/tmp/Quarterly report.zip".into(), received: 1_500_000, total: 6_000_000, speed: 500_000, state: DownloadState::Going, url: "https://www.gnu.org/report.zip".into() };
    replay.borrow_mut().deliver(Event::Download(d));
    settle(&mut rt);
    let card = texts_in(&rt, "downloads");
    assert!(card.iter().any(|t| t == "Quarterly report.zip"), "the download is in the sidebar: {card:?}");
    click_label(&mut rt, "Cancel download");
    settle(&mut rt);
    assert!(rt.state.downloads.is_empty(), "cancelled and gone");
    played_to_the_end(&replay, "download");
}

/// The page's Stop button, while it loads.
#[test]
fn stop_a_loading_page() {
    let mut steps = trace("open-page.jsonl");
    // Stop right after the load starts: keep only what Chromium sent up to its first Loading.
    let first_loading = steps.iter().position(|s| matches!(s, Step::Got(Event::Loading { loading: true, .. }))).unwrap();
    steps.truncate(first_loading + 1);
    steps.push(Step::Sent(Command::FocusPage(TAB)));
    steps.push(Step::Sent(Command::Stop(TAB)));
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "www.gnu.org");
    assert!(rt.state.b.tab(TabId(TAB)).is_some_and(|t| t.loading));
    click_label(&mut rt, "Reload");
    played_to_the_end(&replay, "stop");
}

/// The same flow against a trace recorded through the real app, with its true interleaving
/// (FocusPage before any event). The live app also set the colour scheme once before Ready, at
/// start-up in main.rs, which a test's state does not run: that one line is skipped here.
#[test]
fn open_a_page_against_a_trace_from_the_real_app() {
    let mut steps = trace("open-page-live.jsonl");
    assert_eq!(steps.first(), Some(&Step::Sent(Command::SetColorScheme(Some(false)))), "the live start-up line this test skips");
    steps.remove(0);
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "www.gnu.org");
    played_to_the_end(&replay, "open-page-live");
    assert_eq!(rt.state.b.tab(TabId(TAB)).map(|t| t.title.as_str()), Some(TITLE));
    assert_eq!(rt.state.secure.get(&TabId(TAB)), Some(&true), "the lock, as the real app saw it");
}

// ---- events from Chromium and the Mac, and flows with more than one tab ----------------------

/// The open-page flow, then `events` delivered as Chromium (or the Mac) would send them.
fn after_open_page(more: &[Command], tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (mut rt, replay) = app_with(then_sent("open-page.jsonl", more), World::default(), tweak);
    open_from_bar(&mut rt, "www.gnu.org");
    (rt, replay)
}

fn deliver(rt: &mut Runtime<State>, replay: &RefCell<Replay>, e: Event) {
    replay.borrow_mut().deliver(e);
    settle(rt);
}

/// A restored session: only the active tab's page is made at start; switching to another tab
/// makes its page then and gives it the keyboard; switching back only gives the keyboard.
#[test]
fn switching_tabs_makes_a_page_once_and_focuses_it() {
    let (home, next) = (format!("http://{HOME}"), format!("http://{NEXT}"));
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(Some(false))),
        Step::Sent(Command::CreateTab { tab: 4, url: next.clone() }),
        Step::Sent(Command::CreateTab { tab: 3, url: home.clone() }),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::FocusPage(4)),
    ];
    let (h, n) = (home.clone(), next.clone());
    let (mut rt, replay) = app_with(steps, World::default(), move |s| {
        let space = s.b.active_space;
        assert_eq!(s.b.new_tab(space, &h), Ok(TabId(3)));
        assert_eq!(s.b.new_tab(space, &n), Ok(TabId(4)));
    });
    settle(&mut rt);
    assert_eq!(rt.state.created, [TabId(4)].into(), "only the active tab's page is made at start");
    key(&mut rt, Key::Command('1'), true);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    key(&mut rt, Key::Command('2'), true);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    played_to_the_end(&replay, "switch-tabs");
}

/// A link that asks for a new tab: a page is made for it; in front only when the page asked.
#[test]
fn a_link_opens_a_tab_in_front_or_behind() {
    for foreground in [true, false] {
        let url = format!("http://{NEXT}");
        let (mut rt, replay) = after_open_page(&[Command::CreateTab { tab: 4, url: url.clone() }], |_| {});
        deliver(&mut rt, &replay, Event::OpenTab { from: TAB, url, foreground });
        assert!(rt.state.b.tab(TabId(4)).is_some(), "the new tab is in the sidebar");
        assert_eq!(rt.state.b.current().active, Some(TabId(if foreground { 4 } else { TAB })), "foreground={foreground}");
        played_to_the_end(&replay, "open-tab");
    }
}

/// A link from another app opens a tab, gives it the keyboard and brings Lointain forward.
#[test]
fn a_link_from_another_app_opens_and_comes_forward() {
    let url = format!("http://{NEXT}");
    let (mut rt, replay) = after_open_page(&[Command::CreateTab { tab: 4, url: url.clone() }, Command::FocusPage(4), Command::Activate], |_| {});
    deliver(&mut rt, &replay, Event::OpenUrl(url));
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    played_to_the_end(&replay, "open-url");
}

/// A browser shortcut pressed while the page had the keyboard runs as if pressed in the window.
#[test]
fn a_shortcut_from_the_page_runs() {
    let (mut rt, replay) = after_open_page(&[Command::CloseTab(TAB)], |_| {});
    deliver(&mut rt, &replay, Event::Shortcut("tab.close".into()));
    assert!(rt.state.b.tab(TabId(TAB)).is_none(), "⌘W from inside the page closed the tab");
    played_to_the_end(&replay, "shortcut");
}

/// A page that closed itself (window.close() after a sign-in) closes its tab.
#[test]
fn a_page_that_closes_itself_closes_its_tab() {
    let (mut rt, replay) = after_open_page(&[Command::CloseTab(TAB)], |_| {});
    deliver(&mut rt, &replay, Event::Closed(TAB));
    assert!(rt.state.b.tab(TabId(TAB)).is_none());
    played_to_the_end(&replay, "closed");
}

/// A failed load marks the tab in the sidebar; a crash marks it and says so.
#[test]
fn a_failed_load_and_a_crash_are_marked() {
    let (mut rt, replay) = after_open_page(&[], |_| {});
    deliver(&mut rt, &replay, Event::LoadFailed(TAB, "https://www.gnu.org/".into()));
    assert!(rt.state.failed.contains(&TabId(TAB)));
    let label = format!("{TITLE} (did not load)");
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some(&label)), "the tab row says it did not load");
    played_to_the_end(&replay, "load-failed");

    let (mut rt, replay) = after_open_page(&[], |_| {});
    assert!(!texts(&rt).iter().any(|t| t.starts_with("This page stopped working")));
    deliver(&mut rt, &replay, Event::Crashed(TAB));
    assert!(rt.state.failed.contains(&TabId(TAB)));
    assert!(texts(&rt).iter().any(|t| t.starts_with("This page stopped working")), "the crash is said");
    played_to_the_end(&replay, "crashed");
}

/// Chromium names a page's icon: the app fetches it.
#[test]
fn a_named_favicon_is_fetched() {
    let icon = "https://www.gnu.org/graphics/heckert_gnu.ico".to_string();
    let (mut rt, replay) = after_open_page(&[Command::FetchFavicon { tab: TAB, url: icon.clone() }], |_| {});
    deliver(&mut rt, &replay, Event::Favicon(TAB, icon));
    played_to_the_end(&replay, "favicon");
}

/// Deleting a space closes its pages in Chromium.
#[test]
fn deleting_a_space_closes_its_pages() {
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::FocusPage(TAB), Command::CloseTab(TAB)], |_| {});
    run_from_bar(&mut rt, "delete this space");
    assert!(rt.state.b.tab(TabId(TAB)).is_none());
    assert_eq!(rt.state.b.spaces.len(), 1, "one space left");
    played_to_the_end(&replay, "delete-space");
}

/// An extension's popup picked again from the bar closes.
#[test]
fn an_extension_popup_picked_again_closes() {
    let id = "abcdefghijklmnopabcdefghijklmnop";
    let url = format!("chrome-extension://{id}/popup.html");
    let more = [Command::ClosePopover, Command::FocusPage(TAB), Command::OpenPopover { tab: TAB, url }, Command::ClosePopover, Command::FocusPage(TAB), Command::ClosePopover];
    let ext = lointain::extensions::Extension { id: id.into(), name: "Hello Popup".into(), page: Some("popup.html".into()), popup: true, icon: None };
    let (mut rt, replay) = after_open_page(&more, |s| s.extensions = vec![ext]);
    run_from_bar(&mut rt, "hello popup");
    assert_eq!(rt.state.popover.as_deref(), Some(id));
    run_from_bar(&mut rt, "hello popup");
    assert_eq!(rt.state.popover, None, "the second pick closes it");
    played_to_the_end(&replay, "popup-toggle");
}

/// Find closed some other way than its own keys (another app took the keyboard, so the bar
/// closed) still clears the page's highlights.
#[test]
fn find_closed_from_outside_clears_the_highlights() {
    use lointain_engine::Event as E;
    let more = [Command::ClosePopover, Command::Find { tab: TAB, text: "g".into(), forward: true, next: false }, Command::FocusPage(TAB), Command::StopFinding(TAB)];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    {
        let mut r = replay.borrow_mut();
        r.world.app_active = false;
        r.world.key_page = Some(TAB);
    }
    key(&mut rt, Key::Command('f'), true);
    key(&mut rt, Key::Text("g".into()), false);
    deliver(&mut rt, &replay, E::Found { tab: TAB, count: 4, active: 0, last: true });
    assert!(rt.state.find.found.is_some());
    deliver(&mut rt, &replay, E::PageFocused(TAB));
    assert!(!rt.state.bar.open, "another app took the keyboard: find closed");
    assert_eq!(rt.state.find.found, None);
    played_to_the_end(&replay, "find-outside");
}
