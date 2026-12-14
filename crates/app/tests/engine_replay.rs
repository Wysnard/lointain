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
    // Each test its own folder (named after it), emptied first: nothing carries over.
    let name = std::thread::current().name().unwrap_or("replay").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-engine-replay-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(dir, Config::default(), Theme::default_theme(), Browser::first_run(&Config::default().spaces), vec![], Default::default(), engine);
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
fn played_to_the_end(replay: &RefCell<Replay>, flow: &str) {
    let r = replay.borrow();
    assert!(r.mismatches.is_empty(), "{flow}: the app went off script: {:#?}\nsent: {:#?}", r.mismatches, r.sent);
    assert!(r.finished(), "{flow}: the trace was not played to its end; next expected: {:?}", r.expected());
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
    let pill = texts_in(&rt, "find-count").concat();
    assert_eq!(pill, "1 / 3", "the find pill shows Chromium's count; it shows {pill:?}");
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
    let shown = |r: &RefCell<Replay>| r.borrow().host.iter().rev().find_map(|h| if let Host::Show(t, rect, _) = h { Some((*t, *rect)) } else { None });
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
    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        s.config.sidebar.extension_open = "popover".into();
        s.extensions = vec![ext];
    });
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
    let d = Download { id: 7, name: "Quarterly report.zip".into(), path: "/tmp/Quarterly report.zip".into(), received: 1_500_000, total: 6_000_000, speed: 500_000, state: DownloadState::Going, url: "https://www.gnu.org/report.zip".into(), private: false };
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
    assert_eq!(steps.first(), Some(&Step::Sent(Command::SetColorScheme(None))), "the live start-up line this test skips");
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
        Step::Sent(Command::SetColorScheme(None)),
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
        deliver(&mut rt, &replay, Event::OpenTab { from: TAB, url, foreground, private: false });
        assert!(rt.state.b.tab(TabId(4)).is_some(), "the new tab is in the sidebar");
        assert_eq!(rt.state.b.current().active, Some(TabId(if foreground { 4 } else { TAB })), "foreground={foreground}");
        played_to_the_end(&replay, "open-tab");
    }
}

/// An HTTP(S) link from another app opens in the standalone lightweight window, comes forward,
/// and promotes into a normal tab when "Open in tab" is chosen.
#[test]
fn a_link_from_another_app_opens_and_comes_forward() {
    let url = format!("http://{NEXT}");
    let qk = lointain_engine::LINK_PREVIEW_BASE;
    let (mut rt, replay) = after_open_page(
        &[
            Command::CreateTab { tab: qk, url: url.clone() },
            Command::FocusPage(qk),
            Command::Activate,
            Command::PromoteTab { from: qk, to: 4 },
            Command::FocusPage(4),
            Command::Activate,
        ],
        |_| {},
    );
    deliver(&mut rt, &replay, Event::OpenUrl(url));
    assert!(rt.state.quick_preview.is_some(), "HTTP(S) external OpenUrl opens lightweight window");
    assert_eq!(rt.state.b.current().active, Some(TabId(TAB)), "main window stays on its tab until promoted");
    rt.state.promote_quick_preview(&mut rune::Tx::default());
    settle(&mut rt);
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

/// Quitting closes the page on screen with the browser window: its tab stays in the saved session.
#[test]
fn a_page_closed_by_quitting_keeps_its_tab() {
    let (mut rt, replay) = after_open_page(&[], |_| {});
    rt.state.quitting = true;
    deliver(&mut rt, &replay, Event::Closed(TAB));
    assert!(rt.state.b.tab(TabId(TAB)).is_some(), "the tab stays for the next launch");
    played_to_the_end(&replay, "closed-at-quit");
}

/// A failed load marks the tab in the sidebar and shows native recovery; a crash marks it and
/// shows native in-pane recovery without a duplicate crash toast.
#[test]
fn a_failed_load_and_a_crash_are_marked() {
    let (mut rt, replay) = after_open_page(&[], |_| {});
    deliver(&mut rt, &replay, Event::LoadFailed(TAB, "https://www.gnu.org/".into()));
    assert!(rt.state.failed.contains(&TabId(TAB)));
    assert!(rt.state.is_recovery_tab(TabId(TAB)));
    let label = format!("{TITLE} (did not load)");
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some(&label)), "the tab row says it did not load");
    assert!(texts(&rt).iter().any(|t| t == "This page didn’t load"), "native recovery heading shown");
    played_to_the_end(&replay, "load-failed");

    let (mut rt, replay) = after_open_page(&[], |_| {});
    assert!(!texts(&rt).iter().any(|t| t == "This tab stopped working"));
    deliver(&mut rt, &replay, Event::Crashed(TAB));
    assert!(rt.state.failed.contains(&TabId(TAB)));
    assert!(rt.state.is_recovery_tab(TabId(TAB)));
    assert!(rt.state.toast.is_empty(), "must not emit a duplicate crash toast");
    assert!(texts(&rt).iter().any(|t| t == "This tab stopped working"), "native crash recovery heading shown");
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
    let (mut rt, replay) = after_open_page(&more, |s| {
        s.config.sidebar.extension_open = "popover".into();
        s.extensions = vec![ext];
    });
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

// ---- every way in: clicks, the toolbar, spaces, settings (from the sweep, verify/sweep.py) ---

fn click_rect(rt: &mut Runtime<State>, r: [f32; 4]) {
    let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

/// Click the element drawing this text (its row takes the press).
fn click_text(rt: &mut Runtime<State>, t: &str) {
    let r = rt.elements().into_iter().find(|e| e.text.as_deref() == Some(t) && !e.exiting).unwrap_or_else(|| panic!("no text {t:?} on screen")).rect;
    click_rect(rt, r);
}

fn click_key(rt: &mut Runtime<State>, k: &str) {
    let r = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(k) && !e.exiting).unwrap_or_else(|| panic!("no element keyed {k:?}")).rect;
    click_rect(rt, r);
}

fn shortcut(rt: &mut Runtime<State>, replay: &RefCell<Replay>, id: &str) {
    deliver(rt, replay, Event::Shortcut(id.into()));
}

/// A restored session in the first space: these addresses as tabs 3, 4, ... (no page made
/// yet), the last one active.
fn session(urls: &[&str]) -> impl FnOnce(&mut State) {
    let urls: Vec<String> = urls.iter().map(|u| format!("http://{u}")).collect();
    move |s: &mut State| {
        let space = s.b.active_space;
        for u in &urls {
            s.b.new_tab(space, u).unwrap();
        }
    }
}

fn started(first_page: u64, url: &str) -> Vec<Step> {
    vec![Step::Got(Event::Ready), Step::Sent(Command::SetColorScheme(None)), Step::Sent(Command::CreateTab { tab: first_page, url: format!("http://{url}") })]
}

fn with(mut steps: Vec<Step>, more: &[Command]) -> Vec<Step> {
    steps.extend(more.iter().cloned().map(Step::Sent));
    steps
}

/// Clicking a tab's row picks it (its page is made then); its close button closes it and makes
/// the page of the tab that takes its place.
#[test]
fn clicking_a_tab_row_and_its_close_button() {
    let steps = with(started(4, NEXT), &[Command::CreateTab { tab: 3, url: format!("http://{HOME}") }, Command::FocusPage(3)]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    click_key(&mut rt, "tab-3");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    played_to_the_end(&replay, "click-row");

    let steps = with(started(4, NEXT), &[Command::CloseTab(4), Command::CreateTab { tab: 3, url: format!("http://{HOME}") }]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    click_label(&mut rt, "Close tab");
    settle(&mut rt);
    assert!(rt.state.b.tab(TabId(4)).is_none());
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    played_to_the_end(&replay, "click-close");
}

/// Next and previous tab, close, and reopen the closed tab, as keys.toml runs them.
#[test]
fn next_previous_close_and_reopen() {
    let (home, next) = (format!("http://{HOME}"), format!("http://{NEXT}"));
    let steps = with(started(4, NEXT), &[
        Command::CreateTab { tab: 3, url: home.clone() },
        Command::FocusPage(3),
        Command::FocusPage(4),
        Command::CloseTab(4),
        Command::CreateTab { tab: 5, url: next.clone() },
        Command::FocusPage(5),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    shortcut(&mut rt, &replay, "tab.next");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)), "next wraps to the first tab");
    shortcut(&mut rt, &replay, "tab.prev");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    shortcut(&mut rt, &replay, "tab.close");
    shortcut(&mut rt, &replay, "tab.reopen");
    assert_eq!(rt.state.b.tab(TabId(5)).map(|t| t.url.as_str()), Some(next.as_str()), "the closed tab comes back");
    played_to_the_end(&replay, "next-prev-reopen");
}

/// The other space's tab gets its page when you go there: by its dot, from the bar, with the
/// next-space key, or when the space you are in is deleted.
#[test]
fn going_to_another_space_makes_its_page() {
    let work_tab = |s: &mut State| {
        let personal = s.b.active_space;
        let work = s.b.spaces.iter().find(|sp| sp.name == "Work").unwrap().id;
        s.b.new_tab(work, &format!("http://{NEXT}")).unwrap(); // tab 3, in Work
        s.b.new_tab(personal, &format!("http://{HOME}")).unwrap(); // tab 4, in Personal: active
    };
    let make_work = Command::CreateTab { tab: 3, url: format!("http://{NEXT}") };
    for how in ["dot", "bar", "key", "delete"] {
        let more: Vec<Command> = match how {
            // Going there gives its page the keys (FocusPage 3).
            "dot" | "key" => vec![make_work.clone(), Command::FocusPage(3)],
            "bar" => vec![Command::ClosePopover, Command::FocusPage(4), make_work.clone(), Command::FocusPage(3)],
            // Deleting a space moves to the next without a switch: no focus handed over.
            _ => vec![Command::ClosePopover, Command::FocusPage(4), Command::CloseTab(4), make_work.clone()],
        };
        let (mut rt, replay) = app_with(with(started(4, HOME), &more), World::default(), work_tab);
        settle(&mut rt);
        match how {
            "dot" => click_label(&mut rt, "Space Work"),
            "bar" => {
                key(&mut rt, Key::Command('t'), true);
                for c in "work".chars() {
                    key(&mut rt, Key::Text(c.to_string()), false);
                }
                key(&mut rt, Key::Down, false);
                key(&mut rt, Key::Enter, false);
            }
            "key" => shortcut(&mut rt, &replay, "space.next"),
            _ => run_from_bar(&mut rt, "delete this space"),
        }
        settle(&mut rt);
        assert_eq!(rt.state.b.current().name, "Work", "{how}");
        played_to_the_end(&replay, how);
    }
}

/// The New space button opens inline Space naming in the sidebar header and adds a space on Enter.
#[test]
fn the_new_space_button() {
    let mut steps = trace("open-page.jsonl");
    steps.push(Step::Sent(Command::FocusUi));
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "www.gnu.org");
    click_label(&mut rt, "New space");
    assert!(rt.state.creating_space.is_some(), "footer + opens inline Space creation");
    assert_eq!(rt.state.b.spaces.len(), 2, "no phantom Space before commit");
    for c in "Research".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.creating_space.is_none());
    assert_eq!(rt.state.b.spaces.len(), 3);
    assert_eq!(rt.state.b.current().name, "Research");
    played_to_the_end(&replay, "new-space");
}

/// Back, Forward and Reload from the toolbar, with the sidebar shown and hidden, against
/// Chromium's recorded answers (navigate.jsonl, as ⌘[ ⌘] ⌘R play it).
#[test]
fn the_toolbar_buttons_in_both_layouts() {
    for hidden in [false, true] {
        let (mut rt, replay) = app(trace("navigate.jsonl"));
        open_from_bar(&mut rt, HOME);
        key(&mut rt, Key::Command('l'), true);
        for c in NEXT.chars() {
            key(&mut rt, Key::Text(c.to_string()), false);
        }
        key(&mut rt, Key::Enter, false);
        settle(&mut rt);
        if hidden {
            click_label(&mut rt, "Hide sidebar");
            for _ in 0..60 {
                rt.frame(1.0 / 60.0);
            }
            assert!(!rt.state.sidebar);
        }
        click_label(&mut rt, "Back");
        assert_eq!(rt.state.b.tab(TabId(TAB)).map(|t| t.url.clone()), Some(format!("http://{HOME}")), "back, hidden={hidden}");
        click_label(&mut rt, "Forward");
        assert_eq!(rt.state.b.tab(TabId(TAB)).map(|t| t.url.clone()), Some(format!("http://{NEXT}")), "forward, hidden={hidden}");
        if hidden {
            click_label(&mut rt, "Show sidebar");
            for _ in 0..60 {
                rt.frame(1.0 / 60.0);
            }
            assert!(rt.state.sidebar);
        }
        click_label(&mut rt, "Reload");
        key(&mut rt, Key::Command('w'), true);
        settle(&mut rt);
        played_to_the_end(&replay, if hidden { "toolbar-hidden" } else { "toolbar" });
    }
}

/// An error while the sidebar is hidden still shows the persistent floating toast pill in full
/// and can be dismissed without disturbing the collapsed sidebar.
#[test]
fn a_notice_with_the_sidebar_hidden_shows_and_dismisses_in_full() {
    let (mut rt, replay) = after_open_page(&[], |_| {});
    key(&mut rt, Key::Command('s'), true);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!(!rt.state.sidebar);
    rt.update(|s, _| s.warn("Config could not be read"));
    settle(&mut rt);
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("Config could not be read")), "error toast shown: {:?}", texts_in(&rt, "notice"));
    click_label(&mut rt, "Dismiss");
    assert!(rt.state.toast.is_empty(), "error toast dismissed");
    assert!(!rt.state.sidebar, "sidebar stays collapsed");
    played_to_the_end(&replay, "notice-pill");
}

/// The bar by every way in and out: the address pill (edit), the New tab row, the empty page's
/// Go anywhere field, a click on a result, Escape and the bar's own key.
#[test]
fn the_bar_opens_and_closes_every_way() {
    // The empty page: "Go anywhere", then a click on the first result.
    let (mut rt, replay) = app(trace("open-page.jsonl"));
    settle(&mut rt);
    click_text(&mut rt, "Go anywhere");
    assert!(rt.state.bar.open);
    for c in "www.gnu.org".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    click_key(&mut rt, "result-0");
    played_to_the_end(&replay, "bar-click");
    assert_eq!(rt.state.b.tab(TabId(TAB)).map(|t| t.title.as_str()), Some(TITLE));

    // Then: the address pill opens the bar on the address; Escape closes it.
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::FocusPage(TAB), Command::ClosePopover, Command::FocusPage(TAB), Command::ClosePopover, Command::FocusPage(TAB)], |_| {});
    click_text(&mut rt, "gnu.org");
    assert!(rt.state.bar.open && rt.state.bar.mode == lointain::state::BarMode::Edit, "the pill edits the address");
    key(&mut rt, Key::Escape, false);
    assert!(!rt.state.bar.open, "Escape closes it");
    click_text(&mut rt, "New tab");
    assert!(rt.state.bar.open && rt.state.bar.mode == lointain::state::BarMode::NewTab);
    key(&mut rt, Key::Command('t'), true);
    assert!(!rt.state.bar.open, "the bar's own key closes it");
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Escape, false);
    played_to_the_end(&replay, "bar-ways");
}

/// The empty page offers recent pages; a click opens one.
#[test]
fn a_recent_page_on_the_empty_page_opens() {
    let steps = vec![Step::Got(Event::Ready), Step::Sent(Command::SetColorScheme(None)), Step::Sent(Command::CreateTab { tab: 3, url: format!("http://{HOME}") }), Step::Sent(Command::FocusPage(3))];
    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        s.history = vec![lointain_core::commands::HistoryEntry { url: format!("http://{HOME}"), title: "Lointain test home".into(), visits: 3, last: 1 }];
    });
    settle(&mut rt);
    click_text(&mut rt, "Lointain test home");
    assert!(rt.state.b.tab(TabId(3)).is_some());
    played_to_the_end(&replay, "recent");
}

/// A pinned tab's tile picks it.
#[test]
fn a_pinned_tile_picks_its_tab() {
    let steps = with(started(4, NEXT), &[Command::CreateTab { tab: 3, url: format!("http://{HOME}") }, Command::FocusPage(3)]);
    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        session(&[HOME, NEXT])(s);
        s.b.pin(TabId(3)).unwrap();
        let _ = s.b.select_tab(TabId(4));
    });
    settle(&mut rt);
    click_key(&mut rt, "pin-3");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    played_to_the_end(&replay, "pinned");
}

/// Settings reach the engine: at start (download folder, popup side, corners, popup look), on
/// Ready (take back the link handler), and a config change applies the page scheme.
#[test]
fn settings_reach_the_engine() {
    let steps = then_sent("open-page.jsonl", &[Command::SetColorScheme(Some(true))]);
    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        s.apply_config();
        s.apply_theme();
    });
    open_from_bar(&mut rt, "www.gnu.org");
    {
        let r = replay.borrow();
        let has = |f: &dyn Fn(&Host) -> bool| r.host.iter().any(f);
        assert!(has(&|h| matches!(h, Host::DownloadDir(_))), "download folder");
        assert!(has(&|h| matches!(h, Host::PopoverLeft(false))), "popup side");
        assert!(has(&|h| matches!(h, Host::CornerRadius(_))), "page corners");
        assert!(has(&|h| matches!(h, Host::PopoverLook(_))), "popup look");
        assert!(has(&|h| matches!(h, Host::ListenForUrls)), "the link handler, taken back on Ready");
        let parent = r.host.iter().position(|h| matches!(h, Host::ParentFromKeyWindowOnce));
        let show = r.host.iter().position(|h| matches!(h, Host::Show(..)));
        assert!(parent.is_some() && parent < show, "page windows learn their parent before the first is shown");
    }
    rt.update(|s, _| {
        s.config.pages.scheme = "dark".into();
        s.apply_config();
    });
    played_to_the_end(&replay, "settings");
}

/// The palette button opens the appearance panel; picking a swatch, using the inline `#` custom
/// colour picker (including swatch preview while open, two-step Escape, and Apply), and picking a
/// transparency level apply cleanly, persist, and stay inside the sidebar.
#[test]
fn the_palette_button_opens_appearance_panel_and_applies_choices() {
    let dir = config_dir("appearance-panel");
    let (mut rt, replay) = app_in(
        &dir,
        vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::SetColorScheme(None)),
        ],
    );
    settle(&mut rt);
    assert!(!rt.state.appearance_open);
    click_key(&mut rt, "appearance-button");
    settle(&mut rt);
    assert!(rt.state.appearance_open, "palette button opens the appearance panel");

    // Every child inside the appearance panel stays inside the panel and the sidebar.
    let panel = rt.elements().into_iter().find(|e| e.path.ends_with("/appearance") && !e.exiting).expect("appearance panel rendered").rect;
    for el in rt.elements().into_iter().filter(|e| e.path.contains("/appearance/") && !e.exiting) {
        assert!(
            el.rect[0] >= panel[0] - 0.5 && el.rect[0] + el.rect[2] <= panel[0] + panel[2] + 0.5,
            "element {} {:?} overflows panel {:?}",
            el.path,
            el.rect,
            panel
        );
    }

    // Clicking a palette swatch while the custom picker is closed applies it directly.
    click_key(&mut rt, "swatch-2");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().hue, 2);
    assert_eq!(rt.state.b.current().color, None);

    // Clicking `#` opens the inline custom colour picker without opening the command bar;
    // clicking a preset while open stays open & previews transiently; Escape cancels the draft
    // and keeps the panel open.
    click_key(&mut rt, "swatch-own");
    settle(&mut rt);
    assert!(rt.state.appearance_open, "appearance panel stays open");
    assert!(rt.state.appearance.open, "clicking # toggles the inline custom colour picker");
    assert!(!rt.state.bar.open, "inline custom picker does not open the command bar");
    click_key(&mut rt, "swatch-0");
    settle(&mut rt);
    assert!(rt.state.appearance.open, "clicking a swatch while open keeps picker open");
    assert_eq!(rt.state.appearance.hex_input.text, "#8FB3E6");
    assert_eq!(rt.state.b.current().hue, 2, "preview does not mutate persisted space colour");
    assert_eq!(rt.state.b.current().color, None);
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.appearance.open, "first Escape closes the inline custom picker");
    assert!(rt.state.appearance_open, "first Escape keeps the appearance panel open");
    assert_eq!(rt.state.b.current().hue, 2);
    assert_eq!(rt.state.b.current().color, None);

    // Clicking `#` again, typing a hex code in the inline field, and pressing Enter commits it
    // while keeping the appearance panel open.
    click_key(&mut rt, "swatch-own");
    settle(&mut rt);
    click_key(&mut rt, "appearance-hex-input");
    settle(&mut rt);
    rt.update(|s, _| s.appearance.hex_input = rune::TextEdit::new("#f2a65a"));
    rt.update(|s, _| s.appearance.on_hex_edited());
    settle(&mut rt);
    click_key(&mut rt, "appearance-apply");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().color.as_deref(), Some("#F2A65A"));
    assert!(!rt.state.appearance.open, "Apply closes the inline custom picker");
    assert!(rt.state.appearance_open, "committing a custom colour keeps the appearance panel open");

    // Click a transparency segment in the panel: updates state and persists to config.toml.
    click_key(&mut rt, "glass-high");
    settle(&mut rt);
    let saved = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rt.state.config.transparency, "high");
    assert_eq!(rt.state.glass(), 0.65);
    assert!(saved.lines().any(|l| l.trim() == "transparency = \"high\""), "saved in config.toml: {saved}");

    // Clicking the palette button again closes the panel, and Escape closes it when open.
    click_key(&mut rt, "appearance-button");
    settle(&mut rt);
    assert!(!rt.state.appearance_open);
    click_key(&mut rt, "appearance-button");
    settle(&mut rt);
    assert!(rt.state.appearance_open);
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.appearance_open, "Escape closes the appearance panel");

    // Running "Colour and transparency" while the sidebar is hidden reveals the sidebar and opens
    // the panel; pressing Escape closes the panel and restores the hidden sidebar.
    rt.update(|s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
    settle(&mut rt);
    assert!(!rt.state.sidebar);
    rt.update(|s, tx| s.run(lointain_core::commands::Action::Appearance, tx));
    settle(&mut rt);
    assert!(rt.state.sidebar, "Appearance command reveals a hidden sidebar");
    assert!(rt.state.appearance_open, "Appearance command opens the panel");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.appearance_open, "Escape closes the panel");
    assert!(!rt.state.sidebar, "Escape restores the hidden sidebar");
    played_to_the_end(&replay, "appearance-panel");
}

/// Clicking a tab, opening the bar, or clicking back into the page dismisses the appearance panel.
#[test]
fn appearance_panel_closes_when_returning_to_browsing() {
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::FocusPage(TAB), Command::FocusPage(TAB)], |_| {});
    replay.borrow_mut().world.key_page = Some(TAB);
    click_key(&mut rt, "appearance-button");
    settle(&mut rt);
    assert!(rt.state.appearance_open);

    // Opening the command bar dismisses the panel.
    key(&mut rt, Key::Command('t'), true);
    settle(&mut rt);
    assert!(!rt.state.appearance_open, "opening the bar dismisses the panel");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);

    // Selecting a tab dismisses the panel.
    click_key(&mut rt, "appearance-button");
    settle(&mut rt);
    assert!(rt.state.appearance_open);
    rt.update(|s, _| s.select(lointain_core::TabId(TAB)));
    settle(&mut rt);
    assert!(!rt.state.appearance_open, "selecting a tab dismisses the panel");

    // Clicking the page (PageFocused while page is key) dismisses the panel.
    click_key(&mut rt, "appearance-button");
    settle(&mut rt);
    assert!(rt.state.appearance_open);
    replay.borrow_mut().deliver(Event::PageFocused(TAB));
    settle(&mut rt);
    assert!(!rt.state.appearance_open, "focusing the page dismisses the panel");
    played_to_the_end(&replay, "appearance-dismiss");
}

/// A failed download offers Try again; more downloads than fit offer Show all (opening the
/// in-place Downloads sidebar without leaving the active web page).
#[test]
fn download_try_again_and_show_all() {
    use lointain_engine::{Download, DownloadState};
    let url = "https://www.gnu.org/report.zip".to_string();
    let (mut rt, replay) = after_open_page(&[Command::StartDownload { tab: TAB, url: url.clone() }], |_| {});
    let d = |id: u32, state| Download { id, name: format!("file {id}.zip"), path: format!("/tmp/file {id}.zip"), received: 10, total: 10, speed: 0, state, url: url.clone(), private: false };
    deliver(&mut rt, &replay, Event::Download(d(1, DownloadState::Failed)));
    click_text(&mut rt, "Retry");
    for i in 2..12 {
        replay.borrow_mut().deliver(Event::Download(d(i, DownloadState::Done)));
    }
    settle(&mut rt);
    let more = texts(&rt).into_iter().find(|t| t.starts_with("Show all downloads (")).expect("a Show all row");
    click_text(&mut rt, &more);
    assert!(rt.state.downloads_drawer.open, "Show all opens the in-place Downloads sidebar");
    assert_eq!(rt.state.b.current().active, Some(TabId(TAB)), "active website stays visible");
    played_to_the_end(&replay, "downloads");
}

/// On a compact window where the sidebar shows the 44pt Downloads summary card (no grouped header),
/// clicking the card opens the full in-place Downloads drawer without leaving the active web page.
#[test]
fn compact_downloads_card_opens_drawer() {
    use lointain::extensions::Extension;
    use lointain_engine::{Download, DownloadState};
    let url = "https://www.gnu.org/archive.zip".to_string();
    let (mut rt, replay) = after_open_page(&[], |s| {
        for i in 0..4 {
            s.extensions.push(Extension {
                id: format!("{i:0>32}"),
                name: format!("Ext {i}"),
                page: Some("popup.html".into()),
                popup: true,
                icon: None,
            });
        }
    });
    rt.set_viewport((720.0, 480.0), 1.0);
    settle(&mut rt);
    let d = |id: u32, received: i64, state| Download {
        id,
        name: format!("bundle-{id}.zip"),
        path: format!("/tmp/bundle-{id}.zip"),
        received,
        total: 100_000_000,
        speed: 4_000_000,
        state,
        url: url.clone(),
        private: false,
    };
    deliver(&mut rt, &replay, Event::Download(d(1, 100_000_000, DownloadState::Done)));
    deliver(&mut rt, &replay, Event::Download(d(2, 42_000_000, DownloadState::Going)));
    let els = rt.elements();
    assert!(
        els.iter().all(|e| e.key.as_deref() != Some("downloads-head") || e.exiting),
        "compact 720x480 sidebar with extension tiles must collapse Downloads to the compact card"
    );
    assert!(
        els.iter().any(|e| e.key.as_deref() == Some("downloads-panel") && !e.exiting && e.role == "button"),
        "compact Downloads card button must be visible"
    );
    click_key(&mut rt, "downloads-panel");
    assert!(rt.state.downloads_drawer.open, "clicking compact Downloads card opens the Downloads drawer");
    assert_eq!(rt.state.b.current().active, Some(TabId(TAB)), "active website stays visible");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.downloads_drawer.open, "Escape closes the Downloads drawer back to tabs");
    played_to_the_end(&replay, "compact-downloads-card");
}

/// An extension's options page opens as a tab (from the bar and from its toolbar button); a
/// popup Chromium refuses opens as a tab instead; keys.toml's extension.popup opens the popup.
#[test]
fn extension_buttons_options_and_a_refused_popup() {
    use lointain::extensions::Extension;
    let opts = Extension { id: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(), name: "Opts".into(), page: Some("options.html".into()), popup: false, icon: None };
    let pop = Extension { id: "abcdefghijklmnopabcdefghijklmnop".into(), name: "Hello Popup".into(), page: Some("popup.html".into()), popup: true, icon: None };
    let opts_url = format!("chrome-extension://{}/options.html", opts.id);
    let pop_url = format!("chrome-extension://{}/popup.html", pop.id);

    // Options page, from its sidebar tile, then from the bar (reuses the already-open tab).
    let o = opts.clone();
    let (mut rt, replay) = after_open_page(
        &[
            Command::CreateTab { tab: 4, url: opts_url.clone() },
            Command::FocusPage(4),
            Command::ClosePopover,
            Command::FocusPage(4),
            Command::FocusPage(4),
        ],
        move |s| s.extensions = vec![o],
    );
    click_label(&mut rt, "Opts");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    run_from_bar(&mut rt, "opts");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "reuses open extension tab instead of duplicating");
    played_to_the_end(&replay, "ext-options");

    // A popup Chromium refuses opens as a tab; the keys.toml command tries the popup.
    let p = pop.clone();
    let (mut rt, replay) = app_with(
        then_sent("open-page.jsonl", &[Command::OpenPopover { tab: TAB, url: pop_url.clone() }, Command::CreateTab { tab: 4, url: pop_url.clone() }, Command::FocusPage(4)]),
        World { popover_opens: false, ..World::default() },
        move |s| s.extensions = vec![p],
    );
    open_from_bar(&mut rt, "www.gnu.org");
    shortcut(&mut rt, &replay, "extension.popup");
    assert_eq!(rt.state.popover, None, "refused: not marked open");
    assert!(rt.state.b.tab(TabId(4)).is_some(), "opened as a tab instead");
    played_to_the_end(&replay, "ext-refused");
}

/// Chromium's own pages from the bar each open in a tab; Downloads opens in-place in the sidebar.
#[test]
fn chromium_pages_from_the_bar() {
    let pages = [("manage extensions", "chrome://extensions"), ("load unpacked extension", "chrome://extensions"), ("passwords and privacy", "chrome://settings")];
    let mut more = vec![];
    let mut focused = TAB;
    for (i, (_, url)) in pages.iter().enumerate() {
        let tab = 4 + i as u64;
        more.extend([Command::ClosePopover, Command::FocusPage(focused), Command::CreateTab { tab, url: url.to_string() }, Command::FocusPage(tab)]);
        focused = tab;
    }
    more.extend([Command::ClosePopover, Command::FocusPage(focused)]);
    let (mut rt, replay) = after_open_page(&more, |_| {});
    for (words, _) in pages {
        run_from_bar(&mut rt, words);
    }
    run_from_bar(&mut rt, "downloads");
    assert!(rt.state.downloads_drawer.open, "Downloads command opens in-place sidebar");
    assert_eq!(rt.state.b.current().active, Some(TabId(focused)), "website stays visible");
    played_to_the_end(&replay, "chrome-pages");
}

/// ⌘L with no tab open: the typed address opens a tab (the same commands as ⌘T).
#[test]
fn edit_with_no_tab_opens_one() {
    let (mut rt, replay) = app(trace("open-page.jsonl"));
    settle(&mut rt);
    key(&mut rt, Key::Command('l'), true);
    for c in "www.gnu.org".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    played_to_the_end(&replay, "edit-no-tab");
    assert_eq!(rt.state.b.tab(TabId(TAB)).map(|t| t.title.as_str()), Some(TITLE));
}

/// A tab picked from the bar's results.
#[test]
fn a_tab_picked_from_the_bar() {
    let steps = with(started(4, NEXT), &[Command::ClosePopover, Command::FocusPage(4), Command::CreateTab { tab: 3, url: format!("http://{HOME}") }, Command::FocusPage(3)]);
    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        session(&[HOME, NEXT])(s);
        s.b.tab_mut(TabId(3)).unwrap().title = "Lointain test home".into();
    });
    settle(&mut rt);
    key(&mut rt, Key::Command('t'), true);
    for c in "lointain test home".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)), "the bar switched to the open tab instead of opening another");
    played_to_the_end(&replay, "bar-tab");
}

/// More extensions than fit: the dock's Next chevron brings the hidden ones in, one at a time,
/// and stepping the open popup's button out of view closes the popup (it would point at nothing).
#[test]
fn the_dock_scrolls_to_hidden_extensions() {
    use lointain::extensions::Extension;
    let exts: Vec<Extension> = (0..12).map(|i| Extension { id: format!("{:a<32}", i), name: format!("Ext {i}"), page: Some("popup.html".into()), popup: true, icon: None }).collect();
    let first = exts[0].id.clone();
    let last = exts[11].id.clone();
    let url = format!("chrome-extension://{first}/popup.html");
    let (mut rt, replay) = after_open_page(&[Command::OpenPopover { tab: TAB, url }, Command::ClosePopover], move |s| s.extensions = exts);
    assert!(rt.presented(&format!("ext-{last}")).is_none(), "the 12th starts out of view");
    assert!(rt.presented("ext-more").is_none(), "no +N tile");
    click_key(&mut rt, &format!("ext-{first}"));
    assert_eq!(rt.state.popover.as_deref(), Some(first.as_str()));
    for _ in 0..5 {
        click_key(&mut rt, "ext-dock-next");
    }
    assert!(rt.presented(&format!("ext-{last}")).is_some(), "the 12th is reachable");
    assert!(rt.presented(&format!("ext-{first}")).is_none());
    assert_eq!(rt.state.popover, None, "the popup closed when its button left the dock");
    played_to_the_end(&replay, "ext-dock-scroll");
}

/// Default tab-first extension flow: clicking Bitwarden's sidebar tile opens its extension page
/// as a full tab, clicking it again or picking it from the command bar reuses that tab without
/// duplicates, ⌘1–9 / ⌃Tab skip the tile-owned tab, hover × closes it, and Private browsing
/// hides extension tiles and commands.
#[test]
fn extension_tile_and_bar_open_tab_and_reuse_without_duplicates() {
    use lointain::extensions::Extension;
    let id = "nngceckbapebfimnlniiiahkandclblb";
    let bw_url = format!("chrome-extension://{id}/popup/index.html");
    let bw = Extension {
        id: id.into(),
        name: "Bitwarden Password Manager".into(),
        page: Some("popup/index.html".into()),
        popup: true,
        icon: None,
    };
    let more = [
        // 0. Default ("popover") mode: clicking the tile opens the Arc-style popup over tab 3,
        //    and clicking it again closes the popup.
        Command::OpenPopover { tab: TAB, url: bw_url.clone() },
        Command::ClosePopover,
        // 1. In "tab" mode: click Bitwarden tile -> opens tab 4 and focuses it.
        Command::CreateTab { tab: 4, url: bw_url.clone() },
        Command::FocusPage(4),
        // 2. Switch back to page tab 3.
        Command::FocusPage(TAB),
        // 3. Click Bitwarden tile again -> reuses tab 4 (no CreateTab!).
        Command::FocusPage(4),
        // 4. Switch back to page tab 3, open bar, type "bit", press Enter -> reuses tab 4.
        Command::FocusPage(TAB),
        Command::ClosePopover,
        Command::FocusPage(TAB),
        Command::FocusPage(4),
        // 5. Hover tile and click its close × button -> closes tab 4 and focuses tab 3.
        Command::CloseTab(4),
        // 6. Enter Private space -> extension tiles are hidden.
        Command::FocusUi,
    ];
    let (mut rt, replay) = after_open_page(&more, move |s| s.extensions = vec![bw]);

    // Default ("popover") mode opens a floating popup over the active page, not a new tab.
    let (tile, _) = rt.presented(&format!("ext-{id}")).unwrap();
    click_key(&mut rt, &format!("ext-{id}"));
    let anchor = lointain_engine::PopoverTile { rect: tile.map(f64::from), on_right: false, reduced_motion: false };
    assert!(replay.borrow().host.contains(&Host::PopoverTile(anchor)));
    assert_eq!(rt.state.popover.as_deref(), Some(id), "default mode opens Arc-style popup over page");
    assert_eq!(rt.state.b.current().active, Some(TabId(TAB)));
    click_key(&mut rt, &format!("ext-{id}"));
    assert_eq!(rt.state.popover, None, "second click closes the popup");

    // Switch to "tab" mode: click the Phi-style sidebar tile -> opens tab 4 and reuses it.
    rt.update(|s, _| s.config.sidebar.extension_open = "tab".into());
    click_key(&mut rt, &format!("ext-{id}"));
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.url.as_str()), Some(bw_url.as_str()));
    assert_eq!(rt.state.popover, None, "tab mode opens full tab, not popover");

    // Switch back to the web page, then click the tile again: reuses tab 4.
    rt.update(|s, _| s.select(TabId(TAB)));
    settle(&mut rt);
    let count_before = rt.state.b.tabs.len();
    click_key(&mut rt, &format!("ext-{id}"));
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    assert_eq!(rt.state.b.tabs.len(), count_before, "reusing must not create duplicate tabs");

    // Switch back to web page, type "bit" in command bar: Bitwarden ranks #1 and reuses tab 4.
    rt.update(|s, _| s.select(TabId(TAB)));
    settle(&mut rt);
    run_from_bar(&mut rt, "bit");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    assert_eq!(rt.state.b.tabs.len(), count_before, "command bar also reuses open extension tab");

    // A middle click on the Bitwarden button closes tab 4 cleanly, as on a tab row.
    let ([x, y, w, h], _) = rt.presented(&format!("ext-{id}")).expect("Bitwarden's dock button");
    rt.button_down(x + w / 2.0, y + h / 2.0, rune::PointerButton::Middle);
    rt.button_up(x + w / 2.0, y + h / 2.0, rune::PointerButton::Middle);
    settle(&mut rt);
    assert!(rt.state.b.tab(TabId(4)).is_none(), "a middle click closed the extension tab");
    assert_eq!(rt.state.b.current().active, Some(TabId(TAB)));

    // In Private browsing, extension tiles are hidden cleanly.
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(rt.presented(&format!("ext-{id}")).is_none(), "private browsing hides extension tiles");

    played_to_the_end(&replay, "ext-tab-reuse");
}

/// Covers the remaining extension action sites for seam-sweep:
/// collapsed-strip buttons + overflow `+N`, Settings extension row click, options-only extension
/// in popover mode, closing an open popover when opening a tab, and stale `ext:` command fallback.
#[test]
fn extension_strip_settings_and_edge_paths_reach_the_engine() {
    use lointain::extensions::Extension;
    let exts: Vec<Extension> = (0..6)
        .map(|i| Extension {
            id: format!("{:a<32}", i),
            name: format!("Ext {i}"),
            page: Some(if i == 1 { "options.html".into() } else { "popup.html".into() }),
            popup: i != 1,
            icon: None,
        })
        .collect();
    let id0 = exts[0].id.clone();
    let id1 = exts[1].id.clone();
    let url0 = format!("chrome-extension://{id0}/popup.html");
    let url1 = format!("chrome-extension://{id1}/options.html");
    let stale_url = "chrome-extension://zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz/popup.html".to_string();

    let more = [
        // 1. Collapsed strip click on ext 0 -> opens tab 4.
        Command::CreateTab { tab: 4, url: url0.clone() },
        Command::FocusPage(4),
        // 2. Collapsed strip "+3" -> opens bar (ClosePopover) in Extensions scope.
        Command::ClosePopover,
        // 3. Close bar -> FocusPage(4).
        Command::FocusPage(4),
        // 4. Open Settings -> ClosePopover + FocusUi; click Ext 1 row in Settings -> opens tab 6 (tab 5 is Settings).
        Command::ClosePopover,
        Command::FocusUi,
        Command::CreateTab { tab: 6, url: url1.clone() },
        Command::FocusPage(6),
        // 5. Popover mode on options-only Ext 1 -> reuses tab 6 (FocusPage(6)).
        Command::FocusPage(6),
        // 6. Tab mode with an active popover open -> closes popover first, then focuses tab 4.
        Command::ClosePopover,
        Command::FocusPage(4),
        // 7. Uninstalled `ext:` command id fallback -> opens tab 7 directly.
        Command::CreateTab { tab: 7, url: stale_url.clone() },
        Command::FocusPage(7),
    ];
    let (mut rt, replay) = after_open_page(&more, move |s| {
        s.extensions = exts;
        s.config.sidebar.extension_open = "tab".into();
        s.sidebar = false;
        s.sidebar_shown = 0.0;
    });

    // 1. Click collapsed-strip button for Ext 0.
    click_key(&mut rt, &format!("ext-strip-{id0}"));
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));

    // 2. Click collapsed-strip overflow "+3".
    click_key(&mut rt, "ext-strip-more");
    assert!(
        rt.state.bar.open
            && rt.state.bar.scope == Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Extensions))
    );
    key(&mut rt, Key::Escape, false);
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.bar.open, "second Escape closes the bar after popping scope");

    // 3. Open Settings -> Extensions and click Ext 1 row.
    rt.update(|s, _| s.open_settings_section(lointain::settings::Section::Extensions));
    settle(&mut rt);
    rt.click(&format!("settings-ext-{id1}"));
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(6)));

    // 4. Options-only extension in popover mode falls back to open_or_focus_tab.
    rt.update(|s, _| {
        s.config.sidebar.extension_open = "popover".into();
        lointain::extensions::open(s, &id1);
    });
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(6)));

    // 5. Tab mode with an active popover closes the popover before focusing the tab.
    rt.update(|s, _| {
        s.config.sidebar.extension_open = "tab".into();
        s.popover = Some(id0.clone());
        lointain::extensions::open(s, &id0);
    });
    settle(&mut rt);
    assert_eq!(rt.state.popover, None);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));

    // 6. Stale `ext:` command whose extension is no longer installed falls back to open_tab.
    rt.update(|s, _| {
        assert!(lointain::extensions::run(s, &format!("ext:{stale_url}")));
    });
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(7)));

    played_to_the_end(&replay, "ext-strip-settings-edges");
}

/// A mod's command opens a page and runs a search, each in a new tab.
#[test]
fn a_mod_opens_and_searches() {
    let dir = std::env::temp_dir().join(format!("lointain-replay-mods-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.luau"), "lointain.command({ id = \"go\", title = \"Zebra go\", keywords = \"zebra\" }, function()\n  lointain.open(\"127.0.0.1:47183/next.html\")\n  lointain.search(\"lointain\")\nend)\n").unwrap();
    let mods = lointain::mods::Mods::load(&dir);
    let search = lointain_core::url::search_url(&Config::default().search.url, "lointain");
    let more = [Command::ClosePopover, Command::FocusPage(TAB), Command::CreateTab { tab: 4, url: format!("http://{NEXT}") }, Command::FocusPage(4), Command::CreateTab { tab: 5, url: search }, Command::FocusPage(5)];
    let (mut rt, replay) = after_open_page(&more, move |s| {
        s.mod_commands = mods.commands();
        s.mods = mods;
    });
    run_from_bar(&mut rt, "zebra go");
    let _ = std::fs::remove_dir_all(&dir);
    played_to_the_end(&replay, "mod");
}

/// An address nothing answers, as real Chromium answers it (failed-load.jsonl): the tab is
/// marked as not loaded.
#[test]
fn a_failed_load_from_chromium_is_marked() {
    let (mut rt, replay) = app(trace("failed-load.jsonl"));
    open_from_bar(&mut rt, HOME);
    key(&mut rt, Key::Command('l'), true);
    for c in "127.0.0.1:47184/nothing.html".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    played_to_the_end(&replay, "failed-load");
    assert!(rt.state.failed.contains(&TabId(TAB)), "Chromium's failed load marks the tab");
    assert!(rt.elements().iter().any(|e| e.label.as_deref().is_some_and(|l| l.ends_with("(did not load)"))), "the row says it did not load");
}

/// A click outside the bar closes it (its scrim and its modal both do: see the sweep marks in
/// bar.rs).
#[test]
fn a_click_outside_closes_the_bar() {
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::FocusPage(TAB)], |_| {});
    key(&mut rt, Key::Command('t'), true);
    assert!(rt.state.bar.open);
    click_rect(&mut rt, [1200.0, 780.0, 10.0, 10.0]);
    assert!(!rt.state.bar.open, "a click outside closed the bar");
    played_to_the_end(&replay, "click-outside");
}

// ---- round 6: the call is made, but in the wrong case or with the wrong argument ------------

/// Chromium's `Loaded` clears a tab's "did not load" mark.
#[test]
fn a_page_that_loads_after_failing_is_no_longer_marked() {
    let (mut rt, replay) = after_open_page(&[], |_| {});
    deliver(&mut rt, &replay, Event::LoadFailed(TAB, "https://www.gnu.org/".into()));
    assert!(rt.state.failed.contains(&TabId(TAB)));
    deliver(&mut rt, &replay, Event::Loaded(TAB));
    assert!(!rt.state.failed.contains(&TabId(TAB)), "Loaded clears the mark");
    played_to_the_end(&replay, "loaded");
}

/// A crash in a tab you are not on marks it and stops its spinner, but says nothing over the
/// page you are on.
#[test]
fn a_crash_in_a_background_tab_is_quiet() {
    let (mut rt, replay) = app_with(started(4, NEXT), World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    rt.update(|s, _| s.b.tab_mut(TabId(3)).unwrap().loading = true);
    deliver(&mut rt, &replay, Event::Crashed(3));
    assert!(rt.state.failed.contains(&TabId(3)));
    assert!(!rt.state.b.tab(TabId(3)).unwrap().loading, "its spinner stops");
    assert!(!texts(&rt).iter().any(|t| t.starts_with("This page stopped working")), "no warning over the page in front");
    played_to_the_end(&replay, "bg-crash");
}

/// The sidebar's tab rows are memoized (`view::kept_tab_row`): reused while nothing they draw
/// changed. With strict memo verification on, every reuse is checked against a fresh build and a
/// stale one panics, so each change a row shows (icon, address, loading, title, the bar opening
/// over it) must reach the row's version.
#[test]
fn tab_rows_never_go_stale() {
    rune::memo::set_verify_mode(rune::memo::MemoVerifyMode::STRICT);
    let (mut rt, replay) = after_open_page(&[Command::FetchFavicon { tab: TAB, url: "https://www.fsf.org/favicon.ico".into() }, Command::ClosePopover], |_| {});
    deliver(&mut rt, &replay, Event::FaviconRgba(TAB, 1, 1, vec![255, 0, 0, 255]));
    deliver(&mut rt, &replay, Event::Url(TAB, "https://www.fsf.org/".into()));
    deliver(&mut rt, &replay, Event::Loading { tab: TAB, loading: true, back: true, forward: false, secure: false });
    deliver(&mut rt, &replay, Event::Title(TAB, "Free Software Foundation".into()));
    deliver(&mut rt, &replay, Event::Loading { tab: TAB, loading: false, back: true, forward: false, secure: true });
    assert!(tab_row_texts(&rt, TAB).iter().any(|t| t == "Free Software Foundation"), "the row shows the new title: {:?}", tab_row_texts(&rt, TAB));
    // Typing in the bar rebuilds the window with the rows reused.
    key(&mut rt, Key::Command('t'), true);
    for c in "fsf".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    played_to_the_end(&replay, "rows-stay-fresh");
    assert!(rt.stale_memo_reuses().is_empty(), "stale rows: {:?}", rt.stale_memo_reuses());
    rune::memo::clear_verify_mode();
}

/// A page that moves to another site drops the last site's icon and fetches the new one.
#[test]
fn a_new_site_gets_its_own_icon() {
    let (mut rt, replay) = after_open_page(&[Command::FetchFavicon { tab: TAB, url: "https://www.fsf.org/favicon.ico".into() }], |_| {});
    deliver(&mut rt, &replay, Event::FaviconRgba(TAB, 1, 1, vec![255, 0, 0, 255]));
    assert!(rt.state.favicons.contains_key(&TabId(TAB)));
    deliver(&mut rt, &replay, Event::Url(TAB, "https://www.fsf.org/".into()));
    assert!(!rt.state.favicons.contains_key(&TabId(TAB)), "the old site's icon is gone");
    deliver(&mut rt, &replay, Event::Loading { tab: TAB, loading: false, back: true, forward: false, secure: true });
    played_to_the_end(&replay, "new-site-icon");
}

/// Find's count for another tab is not shown on this one.
#[test]
fn find_ignores_counts_for_another_tab() {
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::Find { tab: TAB, text: "g".into(), forward: true, next: false }], |_| {});
    key(&mut rt, Key::Command('f'), true);
    key(&mut rt, Key::Text("g".into()), false);
    deliver(&mut rt, &replay, Event::Found { tab: 99, count: 7, active: 1, last: true });
    assert_eq!(rt.state.find.found, None);
    played_to_the_end(&replay, "find-other-tab");
}

/// Find: ⇧Enter goes to the previous match, No matches says so, ⌘F closes find, and reopening
/// find with the same words searches again.
#[test]
fn find_previous_no_matches_close_and_reopen() {
    use lointain::find::Found;
    let f = |text: &str, forward: bool, next: bool| Command::Find { tab: TAB, text: text.into(), forward, next };
    let more = [Command::ClosePopover, f("g", true, false), f("g", false, true), Command::StopFinding(TAB), Command::FocusPage(TAB), Command::ClosePopover, f("g", true, false)];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    key(&mut rt, Key::Command('f'), true);
    key(&mut rt, Key::Text("g".into()), false);
    deliver(&mut rt, &replay, Event::Found { tab: TAB, count: 0, active: 0, last: true });
    assert!(texts_in(&rt, "find").iter().any(|t| t == "No matches"), "{:?}", texts_in(&rt, "find"));
    deliver(&mut rt, &replay, Event::Found { tab: TAB, count: 4, active: 2, last: true });
    rt.key(KeyEvent { key: Key::Enter, mods: Mods { shift: true, ..Default::default() } });
    settle(&mut rt);
    key(&mut rt, Key::Command('f'), true);
    assert!(!rt.state.bar.open, "⌘F closes find");
    key(&mut rt, Key::Command('f'), true);
    settle(&mut rt);
    assert_eq!(rt.state.bar.query.text, "g", "find reopens with the last words");
    assert_eq!(rt.state.find.found, None::<Found>);
    played_to_the_end(&replay, "find-prev");
}

/// Dismissing a finished download only removes its card: nothing to cancel.
#[test]
fn dismissing_a_finished_download_cancels_nothing() {
    use lointain_engine::{Download, DownloadState};
    let (mut rt, replay) = after_open_page(&[], |_| {});
    let d = |state| Download { id: 9, name: "done.zip".into(), path: "/tmp/done.zip".into(), received: 5, total: 10, speed: 1, state, url: "https://www.gnu.org/done.zip".into(), private: false };
    deliver(&mut rt, &replay, Event::Download(d(DownloadState::Going)));
    deliver(&mut rt, &replay, Event::Download(d(DownloadState::Done)));
    assert_eq!(rt.state.downloads[0].state, DownloadState::Done, "the card follows Chromium's state");
    click_label(&mut rt, "Dismiss");
    assert!(rt.state.downloads.is_empty());
    played_to_the_end(&replay, "dismiss-done");
}

/// With a tab open, an address from ⌘T opens a second tab; from ⌘L it replaces the page, and
/// ⌘Enter from ⌘L opens it in a new tab.
#[test]
fn new_tab_edit_and_cmd_enter() {
    // Addresses no open tab shows, so the bar's first result is to open them, not to switch.
    let (next, home, other) = (format!("http://{NEXT}"), format!("http://{HOME}"), "http://127.0.0.1:47183/other.html".to_string());
    let more = [
        Command::ClosePopover, Command::FocusPage(TAB), Command::CreateTab { tab: 4, url: next.clone() }, Command::FocusPage(4),
        Command::ClosePopover, Command::FocusPage(4), Command::Navigate { tab: 4, url: home.clone() }, Command::FocusPage(4),
        Command::ClosePopover, Command::FocusPage(4), Command::CreateTab { tab: 5, url: other.clone() }, Command::FocusPage(5),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    run_from_bar(&mut rt, NEXT);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "⌘T opens a second tab");
    let type_in = |rt: &mut Runtime<State>, t: &str| {
        for c in t.chars() {
            key(rt, Key::Text(c.to_string()), false);
        }
    };
    key(&mut rt, Key::Command('l'), true);
    type_in(&mut rt, HOME);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.b.tabs.len(), 2, "⌘L replaces the page, no new tab");
    key(&mut rt, Key::Command('l'), true);
    type_in(&mut rt, "127.0.0.1:47183/other.html");
    key(&mut rt, Key::Enter, true);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(5)), "⌘Enter opens a new tab");
    played_to_the_end(&replay, "new-edit-cmdenter");
}

/// Next and previous tab with three tabs go the right way; ⌘9 goes to the last tab.
#[test]
fn three_tabs_next_previous_and_last() {
    let u = |p: &str| format!("http://127.0.0.1:47183/{p}.html");
    let steps = with(started(5, "127.0.0.1:47183/c.html"), &[
        Command::CreateTab { tab: 3, url: u("a") }, Command::FocusPage(3),
        Command::CreateTab { tab: 4, url: u("b") }, Command::FocusPage(4),
        Command::FocusPage(3),
        Command::FocusPage(5),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&["127.0.0.1:47183/a.html", "127.0.0.1:47183/b.html", "127.0.0.1:47183/c.html"]));
    settle(&mut rt);
    shortcut(&mut rt, &replay, "tab.next");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)), "next from the last wraps to the first");
    shortcut(&mut rt, &replay, "tab.next");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    shortcut(&mut rt, &replay, "tab.prev");
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    key(&mut rt, Key::Command('9'), true);
    assert_eq!(rt.state.b.current().active, Some(TabId(5)), "⌘9 is the last tab");
    played_to_the_end(&replay, "three-tabs");
}

/// A closed tab comes back in its own space, even from another; a deleted space's pages go on
/// the reopen list; previous space goes back.
#[test]
fn reopen_goes_to_the_tabs_space_and_deleted_spaces_reopen() {
    let next = format!("http://{NEXT}");
    // In Work: open a tab and close it; back in Personal, reopen it.
    // A space switch hands the keys over too: to the browser for an empty space (FocusUi), to
    // its page otherwise (FocusPage 3 back in Personal).
    let more = [
        Command::FocusUi,
        Command::CreateTab { tab: 4, url: next.clone() },
        Command::FocusPage(4),
        Command::CloseTab(4),
        Command::FocusPage(3),
        // Reopening moves to the tab's space itself, then the new tab takes the keys.
        Command::CreateTab { tab: 5, url: next.clone() },
        Command::FocusPage(5),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    rt.update(move |s, _| {
        s.switch_space(work);
        s.open_tab(&next);
        let id = s.b.current().active.unwrap();
        s.close(id);
    });
    shortcut(&mut rt, &replay, "space.prev");
    assert_eq!(rt.state.b.current().name, "Personal", "previous space");
    shortcut(&mut rt, &replay, "tab.reopen");
    assert_eq!(rt.state.b.current().name, "Work", "reopened in its own space");
    played_to_the_end(&replay, "reopen-space");
}

/// A deleted space's pages can be reopened one by one.
#[test]
fn a_deleted_spaces_pages_can_be_reopened() {
    let more = [Command::ClosePopover, Command::FocusPage(TAB), Command::CloseTab(TAB), Command::CreateTab { tab: 4, url: "https://www.gnu.org/".into() }, Command::FocusPage(4)];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    run_from_bar(&mut rt, "delete this space");
    shortcut(&mut rt, &replay, "tab.reopen");
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.url.as_str()), Some("https://www.gnu.org/"));
    played_to_the_end(&replay, "reopen-deleted");
}

/// A link from a tab in another space opens in that tab's space.
#[test]
fn a_link_opens_in_its_tabs_space() {
    let url = format!("http://{NEXT}");
    let (mut rt, replay) = after_open_page(&[Command::CreateTab { tab: 4, url: url.clone() }], |_| {});
    let work = rt.state.b.spaces.iter().find(|s| s.name == "Work").unwrap().id;
    rt.update(move |s, _| {
        let _ = s.b.switch_space(work);
    });
    deliver(&mut rt, &replay, Event::OpenTab { from: TAB, url, foreground: false, private: false });
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.space), rt.state.b.tab(TabId(TAB)).map(|t| t.space), "in the linking tab's space");
    played_to_the_end(&replay, "link-space");
}

/// A page taking focus that is not the page window with the keys leaves the bar alone.
#[test]
fn a_focus_event_from_a_page_without_the_keys_leaves_the_bar() {
    let world = World { app_active: false, key_page: None, ..World::default() };
    let (mut rt, replay) = app_with(then_sent("open-page.jsonl", &[Command::ClosePopover]), world, |_| {});
    open_from_bar(&mut rt, "www.gnu.org");
    key(&mut rt, Key::Command('t'), true);
    deliver(&mut rt, &replay, Event::PageFocused(TAB));
    assert!(rt.state.bar.open && rt.state.bar.blurred.is_none(), "not the key page: not a focus grab");
    played_to_the_end(&replay, "focus-not-key");
}

/// The address pill shows a typed address until Chromium says where the page went, and drops it
/// when a load ends without going there (a download).
#[test]
fn the_typed_address_waits_for_chromium() {
    let next = format!("http://{NEXT}");
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::FocusPage(TAB), Command::Navigate { tab: TAB, url: next.clone() }, Command::FocusPage(TAB)], |_| {});
    key(&mut rt, Key::Command('l'), true);
    for c in NEXT.chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.pending.get(&TabId(TAB)), Some(&next), "the typed address shows while it loads");
    deliver(&mut rt, &replay, Event::Loading { tab: TAB, loading: false, back: false, forward: false, secure: true });
    assert_eq!(rt.state.pending.get(&TabId(TAB)), None, "a load that ended elsewhere drops it");
    rt.update(|s, _| {
        s.pending.insert(TabId(TAB), "x".into());
    });
    deliver(&mut rt, &replay, Event::Url(TAB, next.clone()));
    assert_eq!(rt.state.pending.get(&TabId(TAB)), None, "Chromium's address replaces it");
    played_to_the_end(&replay, "pending");
}

/// Typed before Chromium is ready: the tab waits, and its page is made when Ready comes.
#[test]
fn a_tab_opened_before_chromium_is_ready_waits() {
    let steps = vec![
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 3, url: "https://www.gnu.org".into() }),
    ];
    let (mut rt, replay) = app(steps);
    key(&mut rt, Key::Command('t'), true);
    for c in "www.gnu.org".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.created.is_empty(), "no page before Ready");
    deliver(&mut rt, &replay, Event::Ready);
    assert!(rt.state.created.contains(&TabId(3)));
    played_to_the_end(&replay, "before-ready");
}

/// keys.toml's bar.open, pressed while the bar is open, closes it.
#[test]
fn the_bar_key_from_the_page_closes_the_bar() {
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::FocusPage(TAB)], |_| {});
    key(&mut rt, Key::Command('t'), true);
    shortcut(&mut rt, &replay, "bar.open");
    assert!(!rt.state.bar.open);
    played_to_the_end(&replay, "bar-key-page");
}

/// A mod's `lointain.run` runs a built-in command.
#[test]
fn a_mod_runs_a_command() {
    let dir = std::env::temp_dir().join(format!("lointain-replay-modrun-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.luau"), "lointain.command({ id = \"x\", title = \"Quagga close\", keywords = \"quagga\" }, function()\n  lointain.run(\"tab.close\")\nend)\n").unwrap();
    let mods = lointain::mods::Mods::load(&dir);
    let (mut rt, replay) = after_open_page(&[Command::ClosePopover, Command::FocusPage(TAB), Command::CloseTab(TAB)], move |s| {
        s.mod_commands = mods.commands();
        s.mods = mods;
    });
    run_from_bar(&mut rt, "quagga close");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(rt.state.b.tab(TabId(TAB)).is_none());
    played_to_the_end(&replay, "mod-run");
}

/// A saved config file reaches Chromium: reloading it applies the page scheme, the keys and the
/// theme again.
#[test]
fn a_saved_config_file_reaches_chromium() {
    let dir = std::env::temp_dir().join(format!("lointain-replay-config-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    lointain::files::ensure_defaults(&dir);
    let cfg = dir.join("config.toml");
    std::fs::write(&cfg, std::fs::read_to_string(&cfg).unwrap().replace("scheme = \"system\"", "scheme = \"dark\"")).unwrap();
    let steps = then_sent("open-page.jsonl", &[Command::SetColorScheme(Some(true))]);
    let (engine, replay) = Replay::shared(steps);
    let mut s = State::with(dir.clone(), Config::default(), Theme::default_theme(), Browser::first_run(&Config::default().spaces), vec![], Default::default(), engine);
    s.set_keymap(Default::default());
    s.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    open_from_bar(&mut rt, "www.gnu.org");
    let keys_before = replay.borrow().host.iter().filter(|h| matches!(h, Host::PageKeys(_))).count();
    rt.update(|s, _| s.reload_files = true);
    settle(&mut rt);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rt.state.config.pages.scheme, "dark");
    assert!(replay.borrow().host.iter().filter(|h| matches!(h, Host::PageKeys(_))).count() > keys_before, "the keys were handed over again");
    played_to_the_end(&replay, "config-reload");
}

/// A click outside find's pill closes find and clears the highlights.
#[test]
fn a_click_outside_closes_find() {
    let more = [Command::ClosePopover, Command::Find { tab: TAB, text: "g".into(), forward: true, next: false }, Command::StopFinding(TAB), Command::FocusPage(TAB)];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    key(&mut rt, Key::Command('f'), true);
    key(&mut rt, Key::Text("g".into()), false);
    settle(&mut rt);
    click_rect(&mut rt, [700.0, 600.0, 10.0, 10.0]);
    assert!(!rt.state.bar.open, "find closed");
    played_to_the_end(&replay, "find-outside-click");
}

/// A config folder for a test: the defaults, in a fresh temp folder.
fn config_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lointain-replay-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    lointain::files::ensure_defaults(&dir);
    dir
}

/// The app on a real config folder (for flows that read or write its files).
fn app_in(dir: &std::path::Path, steps: Vec<Step>) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    let mut s = State::with(dir.to_path_buf(), Config::default(), Theme::default_theme(), Browser::first_run(&Config::default().spaces), vec![], Default::default(), engine);
    s.set_keymap(Default::default());
    s.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    (rt, replay)
}

/// Picking a space colour (swatch or custom `#hex`) and a transparency level from the bar
/// applies them at once and saves transparency to config.toml without losing other lines.
#[test]
fn picking_colour_and_transparency_from_the_bar_applies_and_saves() {
    let dir = config_dir("appearance-bar");
    let (mut rt, replay) = app_in(
        &dir,
        then_sent(
            "open-page.jsonl",
            &[
                Command::ClosePopover,
                Command::FocusPage(TAB),
                Command::ClosePopover,
                Command::FocusPage(TAB),
                Command::ClosePopover,
                Command::FocusPage(TAB),
            ],
        ),
    );
    open_from_bar(&mut rt, "www.gnu.org");
    rt.state.saver = Some(lointain::files::Saver::new(&dir));
    run_from_bar(&mut rt, "colour green");
    assert_eq!(rt.state.b.current().hue, 2);
    assert_eq!(rt.state.b.current().color, None);

    run_from_bar(&mut rt, "colour #a1b2c3");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().color.as_deref(), Some("#A1B2C3"));

    // The picked colour is saved with the session file (not kept in memory only).
    let session_file = dir.join("session.json");
    let mut session_json = String::new();
    for _ in 0..100 {
        session_json = std::fs::read_to_string(&session_file).unwrap_or_default();
        if session_json.contains("#A1B2C3") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(session_json.contains("#A1B2C3"), "picked colour saved to session.json: {session_json}");

    run_from_bar(&mut rt, "transparency low");
    let saved = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rt.state.config.transparency, "low");
    assert_eq!(rt.state.glass(), 0.25);
    assert!(saved.lines().any(|l| l.trim() == "transparency = \"low\""), "saved in config.toml");
    assert!(saved.contains("[search]"), "other sections of config.toml stay intact");
    played_to_the_end(&replay, "appearance-bar");
}

/// Transparency changed in config.toml while the app runs is applied when the file is reloaded,
/// and an invalid transparency value keeps the last good setting and warns.
#[test]
fn transparency_changed_on_disk_is_applied() {
    let dir = config_dir("transparency-disk");
    // Each reload hands the page scheme to Chromium again (apply_config).
    let (mut rt, replay) = app_in(
        &dir,
        then_sent("open-page.jsonl", &[Command::SetColorScheme(None), Command::SetColorScheme(None)]),
    );
    open_from_bar(&mut rt, "www.gnu.org");
    let cfg = dir.join("config.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    let line = text.lines().find(|l| l.starts_with("transparency = ")).unwrap().to_string();
    std::fs::write(&cfg, text.replace(&line, "transparency = \"high\"")).unwrap();
    rt.update(|s, _| s.reload_files = true);
    settle(&mut rt);
    assert_eq!(rt.state.config.transparency, "high");
    assert_eq!(rt.state.glass(), 0.65);

    // A bad transparency keeps the last good value and shows a sticky notice.
    std::fs::write(&cfg, text.replace(&line, "transparency = \"lots\"")).unwrap();
    rt.update(|s, _| s.reload_files = true);
    settle(&mut rt);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rt.state.config.transparency, "high", "invalid config keeps previous transparency");
    assert!(rt.state.toast.active().is_some_and(|t| t.is_persistent() && t.message.contains("transparency")), "sticky warning shown");
    played_to_the_end(&replay, "transparency-disk");
}

/// What you open is saved for the next launch: the session file names the page.
#[test]
fn an_opened_page_is_saved_for_next_time() {
    let dir = config_dir("session");
    let (engine, replay) = Replay::shared(trace("open-page.jsonl"));
    let mut st = State::with(dir.clone(), Config::default(), Theme::default_theme(), Browser::first_run(&Config::default().spaces), vec![], Default::default(), engine);
    st.set_keymap(Default::default());
    st.bar_inline = true;
    st.saver = Some(lointain::files::Saver::new(&dir));
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(st));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    open_from_bar(&mut rt, "www.gnu.org");
    played_to_the_end(&replay, "session");
    // The saver writes on its own thread: give it a moment.
    let file = dir.join("session.json");
    let mut saved = String::new();
    for _ in 0..100 {
        saved = std::fs::read_to_string(&file).unwrap_or_default();
        if saved.contains("www.gnu.org") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(saved.contains("https://www.gnu.org"), "session.json names the open page: {saved}");
}

// ---- round 7: what the app does after an event, when no command follows --------------------

/// A download's life as Chromium reports it: a nameless first event is ignored; a card follows
/// progress and the total; a failed update with no name keeps the card's name; newest first;
/// Clear finished keeps the running one; Try again only on a failed one.
#[test]
fn a_download_from_start_to_finish() {
    use lointain_engine::{Download, DownloadState as D};
    let (mut rt, replay) = after_open_page(&[], |_| {});
    let ev = |id: u32, name: &str, received: i64, total: i64, state| Event::Download(Download { id, name: name.into(), path: if name.is_empty() { String::new() } else { format!("/tmp/{name}") }, received, total, speed: 100, state, url: format!("https://www.gnu.org/{id}"), private: false });
    deliver(&mut rt, &replay, ev(1, "", 0, 0, D::Going));
    assert!(rt.state.downloads.is_empty(), "a nameless first event makes no card");
    deliver(&mut rt, &replay, ev(1, "a.zip", 100, 1000, D::Going));
    let first = lointain::downloads::status(&rt.state.downloads[0]);
    // Chromium picks the final path once the name is settled: the card takes it.
    replay.borrow_mut().deliver(Event::Download(Download { id: 1, name: "a.zip".into(), path: "/tmp/a (1).zip".into(), received: 300, total: 1000, speed: 100, state: D::Going, url: String::new(), private: false }));
    settle(&mut rt);
    assert_eq!(rt.state.downloads[0].path, "/tmp/a (1).zip", "a new path replaces the old");
    deliver(&mut rt, &replay, ev(1, "a.zip", 600, 2000, D::Going));
    let item = &rt.state.downloads[0];
    assert_eq!((item.received, item.total), (600, 2000), "progress and the total follow Chromium");
    let now = lointain::downloads::status(item);
    assert_ne!(first, now);
    assert!(texts_in(&rt, "downloads").contains(&now), "the card shows {now:?}");
    deliver(&mut rt, &replay, ev(2, "b.zip", 10, 10, D::Done));
    let names: Vec<String> = texts_in(&rt, "downloads").into_iter().filter(|t| t.ends_with(".zip")).collect();
    assert_eq!(names.first().map(String::as_str), Some("b.zip"), "newest first: {names:?}");
    assert!(!texts_in(&rt, "downloads").iter().any(|t| t == "Retry"), "no Retry on running or finished ones");
    deliver(&mut rt, &replay, ev(1, "", 600, 2000, D::Failed));
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 1).map(|i| i.name.as_str()), Some("a.zip"), "a failed update with no name keeps the name");
    assert_eq!(rt.state.downloads.iter().find(|i| i.id == 1).map(|i| i.path.as_str()), Some("/tmp/a.zip"), "and keeps the last path");
    assert!(texts_in(&rt, "downloads").iter().any(|t| t == "Retry"));
    deliver(&mut rt, &replay, ev(3, "c.zip", 1, 10, D::Going));
    click_label(&mut rt, "Clear finished downloads");
    let left: Vec<u32> = rt.state.downloads.iter().map(|i| i.id).collect();
    assert_eq!(left, vec![3], "Clear finished keeps the running one");
    played_to_the_end(&replay, "download-life");
}

/// `[downloads] sidebar = false`: no cards.
#[test]
fn downloads_can_stay_out_of_the_sidebar() {
    use lointain_engine::{Download, DownloadState};
    let (mut rt, replay) = after_open_page(&[], |s| s.config.downloads.sidebar = false);
    deliver(&mut rt, &replay, Event::Download(Download { id: 1, name: "a.zip".into(), path: "/tmp/a.zip".into(), received: 1, total: 2, speed: 1, state: DownloadState::Going, url: String::new(), private: false }));
    assert!(texts_in(&rt, "downloads").is_empty() && !texts(&rt).iter().any(|t| t == "a.zip"));
    played_to_the_end(&replay, "downloads-off");
}

fn locked(rt: &Runtime<State>) -> bool {
    rt.elements().iter().any(|e| e.label.as_deref() == Some("Secure connection") && !e.exiting)
}
fn not_secure(rt: &Runtime<State>) -> bool {
    texts(rt).iter().any(|t| t == "Not secure")
}

/// The address pill through a load: nothing said before Chromium speaks or while it loads; the
/// lock only for the page's own address once Chromium calls it secure; Not secure only for a
/// finished http(s) page Chromium did not call secure; never for chrome:// pages.
#[test]
fn the_address_pill_through_a_load() {
    let (mut rt, replay) = app(then_sent("open-page.jsonl", &[Command::ClosePopover, Command::FocusPage(TAB), Command::Navigate { tab: TAB, url: format!("http://{NEXT}") }, Command::FocusPage(TAB), Command::FetchFavicon { tab: TAB, url: "http://127.0.0.1:47183/favicon.ico".into() }, Command::ClosePopover, Command::FocusPage(TAB), Command::CreateTab { tab: 4, url: "chrome://extensions".into() }, Command::FocusPage(4)]));
    open_from_bar(&mut rt, "www.gnu.org");
    assert!(locked(&rt) && !not_secure(&rt), "a secure page: the lock");
    // A typed address the page has not taken yet: no lock, nothing said, while it loads.
    key(&mut rt, Key::Command('l'), true);
    for c in NEXT.chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    assert!(!locked(&rt), "no lock for an address the page has not taken");
    assert!(!not_secure(&rt), "nothing said while it loads");
    // Chromium answers: an http page, finished, not secure.
    deliver(&mut rt, &replay, Event::Url(TAB, format!("http://{NEXT}")));
    deliver(&mut rt, &replay, Event::Loading { tab: TAB, loading: false, back: true, forward: false, secure: false });
    assert!(!locked(&rt) && not_secure(&rt), "a finished http page: Not secure");
    // Chromium's own pages are never called not secure.
    run_from_bar(&mut rt, "manage extensions");
    deliver(&mut rt, &replay, Event::Loading { tab: 4, loading: false, back: false, forward: false, secure: false });
    assert!(!not_secure(&rt), "chrome:// is not a web page");
    played_to_the_end(&replay, "pill");
}

/// Nothing is said about a page before Chromium reports on it.
#[test]
fn nothing_is_said_before_chromium_reports() {
    let steps = vec![Step::Got(Event::Ready), Step::Sent(Command::SetColorScheme(None)), Step::Sent(Command::ClosePopover), Step::Sent(Command::FocusUi), Step::Sent(Command::CreateTab { tab: 3, url: "http://example.com".into() }), Step::Sent(Command::FocusPage(3))];
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "http://example.com");
    assert!(!not_secure(&rt) && !locked(&rt), "no event yet: neither lock nor warning");
    played_to_the_end(&replay, "before-report");
}

/// With the sidebar hidden, the title bar shows the lock only for a secure page.
#[test]
fn the_hidden_sidebar_title_shows_the_lock_only_when_secure() {
    for secure in [true, false] {
        let mut steps = trace("open-page.jsonl");
        for s in &mut steps {
            if let Step::Got(Event::Loading { secure: x, .. }) = s {
                *x = secure;
            }
        }
        let (mut rt, replay) = app(steps);
        open_from_bar(&mut rt, "www.gnu.org");
        key(&mut rt, Key::Command('s'), true);
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(locked(&rt), secure, "secure={secure}");
        played_to_the_end(&replay, "hidden-title");
    }
}

/// The bar's list: Down and Up move one row, typing starts again at the top, and Enter opens
/// the row picked (its address is what Chromium is asked for).
#[test]
fn arrow_keys_in_the_bar_pick_the_row() {
    let history = |s: &mut State| {
        s.history = (1..=4).map(|i| lointain_core::commands::HistoryEntry { url: format!("http://127.0.0.1:47183/zz{i}.html"), title: format!("Zebra page {i}"), visits: 10 - i, last: i as u64 }).collect();
    };
    // Which address is the third row: the same flow, run once to read it.
    let third = {
        let (mut rt, _) = after_open_page(&[], history);
        key(&mut rt, Key::Command('t'), true);
        for c in "zebra".chars() {
            key(&mut rt, Key::Text(c.to_string()), false);
        }
        match &rt.state.results()[2].target {
            lointain_core::commands::Target::Open(u) => u.clone(),
            other => panic!("row 3 is {other:?}"),
        }
    };
    let more = [Command::ClosePopover, Command::FocusPage(TAB), Command::CreateTab { tab: 4, url: third.clone() }, Command::FocusPage(4)];
    let (mut rt, replay) = after_open_page(&more, history);
    key(&mut rt, Key::Command('t'), true);
    for c in "zebra".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Down, false);
    assert_eq!(rt.state.bar.sel, 1, "Down moves one row");
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Up, false);
    assert_eq!(rt.state.bar.sel, 1, "Up moves back one");
    key(&mut rt, Key::Text(" ".into()), false);
    assert_eq!(rt.state.bar.sel, 0, "typing starts again at the top");
    key(&mut rt, Key::Backspace, false);
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.url.clone()), Some(third), "Enter opened the third row");
    played_to_the_end(&replay, "bar-arrows");
}

/// Chromium closing a page in a background tab closes that tab, not the one in front.
#[test]
fn a_background_page_closing_itself_closes_its_own_tab() {
    let (mut rt, replay) = app_with(with(started(4, NEXT), &[Command::CloseTab(3)]), World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    deliver(&mut rt, &replay, Event::Closed(3));
    assert!(rt.state.b.tab(TabId(3)).is_none() && rt.state.b.tab(TabId(4)).is_some(), "the background tab closed, the front one stayed");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    played_to_the_end(&replay, "bg-closed");
}

/// ⇧⌘T brings back the last closed tab first, then the one before.
#[test]
fn reopen_brings_back_the_last_closed_first() {
    let (a, b) = (format!("http://{HOME}"), format!("http://{NEXT}"));
    let steps = with(started(4, NEXT), &[
        Command::CloseTab(4), Command::CreateTab { tab: 3, url: a.clone() },
        Command::CloseTab(3),
        Command::CreateTab { tab: 5, url: a.clone() }, Command::FocusPage(5),
        Command::CreateTab { tab: 6, url: b.clone() }, Command::FocusPage(6),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    shortcut(&mut rt, &replay, "tab.close"); // NEXT
    shortcut(&mut rt, &replay, "tab.close"); // HOME
    shortcut(&mut rt, &replay, "tab.reopen");
    assert_eq!(rt.state.b.tab(TabId(5)).map(|t| t.url.clone()), Some(a), "the last closed comes back first");
    shortcut(&mut rt, &replay, "tab.reopen");
    assert_eq!(rt.state.b.tab(TabId(6)).map(|t| t.url.clone()), Some(b));
    played_to_the_end(&replay, "reopen-order");
}

/// A page reached by a link goes into history with its title, and the empty page offers it.
#[test]
fn a_page_reached_by_a_link_goes_into_history() {
    let (mut rt, replay) = after_open_page(&[], |_| {});
    deliver(&mut rt, &replay, Event::Url(TAB, "https://www.gnu.org/philosophy/".into()));
    deliver(&mut rt, &replay, Event::Title(TAB, "Philosophy".into()));
    let h = rt.state.history.iter().find(|h| h.url == "https://www.gnu.org/philosophy/").cloned();
    assert_eq!(h.map(|h| h.title), Some("Philosophy".to_string()), "history has the page and its title");
    played_to_the_end(&replay, "history");
}

/// A failed load does not stay in history.
#[test]
fn a_failed_load_leaves_history() {
    let (mut rt, replay) = after_open_page(&[], |_| {});
    deliver(&mut rt, &replay, Event::Url(TAB, "https://nowhere.invalid/".into()));
    assert!(rt.state.history.iter().any(|h| h.url == "https://nowhere.invalid/"));
    deliver(&mut rt, &replay, Event::LoadFailed(TAB, "https://nowhere.invalid/".into()));
    assert!(!rt.state.history.iter().any(|h| h.url == "https://nowhere.invalid/"), "not a page worth finding again");
    played_to_the_end(&replay, "failed-history");
}

/// A config file with a typo keeps the last good settings and says what is wrong.
#[test]
fn a_broken_config_file_keeps_the_last_good_one() {
    let dir = config_dir("broken");
    let (mut rt, replay) = app_in(&dir, then_sent("open-page.jsonl", &[Command::SetColorScheme(Some(false))]));
    open_from_bar(&mut rt, "www.gnu.org");
    rt.update(|s, _| s.config.pages.scheme = "light".into());
    std::fs::write(dir.join("config.toml"), "[pages\nscheme = \"dark\"\n").unwrap();
    rt.update(|s, _| s.reload_files = true);
    settle(&mut rt);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rt.state.config.pages.scheme, "light", "the last good settings stay");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("config.toml")), "the problem is said: {:?}", rt.state.toast.active());
    played_to_the_end(&replay, "broken-config");
}

/// Find: Enter with nothing typed asks Chromium for nothing; a new search shows the waiting
/// dots, not the last count.
#[test]
fn find_enter_on_nothing_and_a_new_search_waits() {
    let more = [Command::ClosePopover, Command::Find { tab: TAB, text: "g".into(), forward: true, next: false }, Command::Find { tab: TAB, text: "gn".into(), forward: true, next: false }];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    key(&mut rt, Key::Command('f'), true);
    key(&mut rt, Key::Enter, false);
    key(&mut rt, Key::Text("g".into()), false);
    deliver(&mut rt, &replay, Event::Found { tab: TAB, count: 9, active: 1, last: true });
    key(&mut rt, Key::Text("n".into()), false);
    assert_eq!(rt.state.find.found, None, "a new search forgets the last count");
    assert!(texts_in(&rt, "find").iter().any(|t| t == "…"), "waiting dots: {:?}", texts_in(&rt, "find"));
    played_to_the_end(&replay, "find-enter-empty");
}

/// The page window is not placed before Chromium is ready.
#[test]
fn no_page_window_is_placed_before_ready() {
    let (mut rt, replay) = app(vec![Step::Sent(Command::ClosePopover), Step::Sent(Command::FocusUi), Step::Sent(Command::FocusPage(3))]);
    key(&mut rt, Key::Command('t'), true);
    for c in "www.gnu.org".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(!replay.borrow().host.iter().any(|h| matches!(h, Host::Show(..))), "no Show before Ready");
    played_to_the_end(&replay, "no-show-before-ready");
}

/// `[mods] enabled = false` loads no mods on reload; `[extensions] buttons` off hides the
/// extension buttons.
#[test]
fn mods_and_extension_buttons_can_be_turned_off() {
    let dir = config_dir("mods-off");
    std::fs::create_dir_all(dir.join("mods")).unwrap();
    std::fs::write(dir.join("mods/t.luau"), "lointain.command({ id = \"x\", title = \"Okapi\", keywords = \"okapi\" }, function() end)\n").unwrap();
    let cfg = dir.join("config.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    std::fs::write(&cfg, format!("{text}\n")).unwrap();
    let (mut rt, replay) = app_in(&dir, then_sent("open-page.jsonl", &[Command::SetColorScheme(None), Command::SetColorScheme(None)]));
    open_from_bar(&mut rt, "www.gnu.org");
    rt.update(|s, _| s.reload_files = true);
    settle(&mut rt);
    assert!(rt.state.mod_commands.iter().any(|m| m.title == "Okapi"), "mods on: the mod loads");
    let off = std::fs::read_to_string(&cfg).unwrap().replace("enabled = true", "enabled = false");
    std::fs::write(&cfg, off).unwrap();
    rt.update(|s, _| s.reload_files = true);
    settle(&mut rt);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!rt.state.mod_commands.iter().any(|m| m.title == "Okapi"), "mods off: none loaded");
    played_to_the_end(&replay, "mods-off");

    // `[sidebar] extensions = false`: no extension buttons by the address.
    let ext = lointain::extensions::Extension { id: "c".repeat(32), name: "Opts".into(), page: Some("o.html".into()), popup: false, icon: None };
    let (rt, _) = after_open_page(&[], move |s| {
        s.extensions = vec![ext];
        s.config.sidebar.extensions = false;
    });
    assert!(!rt.elements().iter().any(|e| e.label.as_deref() == Some("Opts options")), "buttons hidden");
}

/// The keychain hint: a first load that starts is timed, any finished load ends the wait, and a
/// first load still running after 8 s says why the page may be blank.
#[test]
fn the_keychain_hint_waits_for_the_first_load() {
    let (mut rt, replay) = app_with(trace("open-page.jsonl"), World::default(), |s| s.real_keychain = true);
    settle(&mut rt);
    replay.borrow_mut().deliver(Event::Loading { tab: 3, loading: true, back: false, forward: false, secure: false });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.first_load.is_some(), "the first load is timed");
    replay.borrow_mut().deliver(Event::Loading { tab: 3, loading: false, back: false, forward: false, secure: false });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.first_load.is_none() && !rt.state.nothing_loaded, "a finished load ends the wait");

    let (mut rt, replay2) = app_with(trace("open-page.jsonl"), World::default(), |s| s.real_keychain = true);
    settle(&mut rt);
    rt.update(|s, _| s.first_load = Some(std::time::Instant::now() - std::time::Duration::from_secs(9)));
    settle(&mut rt);
    assert!(
        rt.state.toast.active().is_some_and(|t| {
            t.kind == lointain_core::toast::ToastKind::Info
                && t.is_persistent()
                && t.message.starts_with("Waiting on macOS Keychain")
                && t.message.contains("another display")
        }),
        "the hint: {:?}",
        rt.state.toast.active()
    );
    // Stays on screen while nothing has loaded yet (must not vanish after 4 s).
    for _ in 0..50 {
        rt.frame(0.1);
    }
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("Keychain")), "keychain hint must stay while page is still blank");
    // Once a page finishes loading, the keychain hint clears and redraws on the very next frame.
    replay2.borrow_mut().deliver(Event::Loading { tab: 3, loading: false, back: false, forward: false, secure: false });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.toast.is_empty(), "keychain hint must clear after first page finishes loading");
    assert!(texts_in(&rt, "notice").is_empty(), "keychain hint text must disappear from UI immediately on load");
}

/// Two tabs against Chromium's recorded answers (two-tabs.jsonl): open a page, open a second
/// from ⌘T, go back to the first with ⌘1, reload it, close it; the second stays.
#[test]
fn two_tabs_against_chromium() {
    let (mut rt, replay) = app(trace("two-tabs.jsonl"));
    open_from_bar(&mut rt, HOME);
    run_from_bar(&mut rt, NEXT);
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.title.as_str()), Some("Lointain test next"), "the second tab's title from Chromium");
    key(&mut rt, Key::Command('1'), true);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    key(&mut rt, Key::Command('r'), true);
    settle(&mut rt);
    key(&mut rt, Key::Command('w'), true);
    settle(&mut rt);
    assert!(rt.state.b.tab(TabId(3)).is_none());
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "the second tab is in front");
    assert_eq!(rt.state.b.tab(TabId(4)).map(|t| t.title.as_str()), Some("Lointain test next"));
    played_to_the_end(&replay, "two-tabs");
}

// ---- split view ---------------------------------------------------------------------------

fn chord(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

/// The last page placement: (focused page, its rect, the split partner and its rect).
fn last_show(r: &RefCell<Replay>) -> Option<(Option<u64>, [f64; 4], Option<(u64, [f64; 4])>)> {
    r.borrow().host.iter().rev().find_map(|h| if let Host::Show(t, rect, p) = h { Some((*t, *rect, *p)) } else { None })
}

/// The rect of the element with this key, inside its 1 pt edge (where a page window sits).
fn card_of(rt: &Runtime<State>, key: &str) -> [f64; 4] {
    let e = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("no {key} on screen"));
    let r = e.rect;
    [r[0] + 1.0, r[1] + 1.0, r[2] - 2.0, r[3] - 2.0].map(|v| v as f64)
}

fn near(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.6)
}

/// ⌥⌘T opens a page beside the one on screen, both page windows sit on their cards, ⌥⌘\ stacks
/// them, a click in the other page moves the keys there, and closing one leaves the other
/// full size. Against Chromium's recorded answers (split.jsonl).
#[test]
fn a_split_from_the_keyboard() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(trace("split.jsonl"), world, |_| {});
    open_from_bar(&mut rt, HOME);
    let alt_cmd = Mods { cmd: true, alt: true, ..Default::default() };
    chord(&mut rt, Key::Command('t'), alt_cmd);
    assert!(rt.state.bar.open, "⌥⌘T opens the bar");
    assert_eq!(rt.state.bar.mode, lointain::state::BarMode::NewSplit);
    for c in NEXT.chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("the new tab opened in a split");
    assert_eq!((sp.a, sp.b, sp.axis), (TabId(3), TabId(4), lointain_core::Axis::Row), "beside it, on the right");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "the new page has the keys");
    let (main, rect, partner) = last_show(&replay).expect("pages placed");
    assert_eq!(main, Some(4));
    assert!(near(rect, card_of(&rt, lointain::split::PANE_B)), "the new page sits on the right card: {rect:?}");
    let (p, prect) = partner.expect("both pages on screen");
    assert_eq!(p, 3);
    assert!(near(prect, card_of(&rt, lointain::split::PANE_A)), "the first page on the left card: {prect:?}");
    assert!(prect[0] + prect[2] < rect[0], "side by side, not overlapping");
    // Each tab shows which half it is in.
    // The two tabs share one sidebar row.
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("split-3-4")), "one row for the pair");

    // ⌥⌘\ stacks them: same pages, the new one below.
    chord(&mut rt, Key::Command('\\'), alt_cmd);
    assert_eq!(rt.state.b.active_split().map(|s| s.axis), Some(lointain_core::Axis::Column));
    let (_, rect, partner) = last_show(&replay).unwrap();
    let prect = partner.unwrap().1;
    assert!(prect[1] + prect[3] < rect[1] && (prect[0] - rect[0]).abs() < 0.5, "stacked: {prect:?} above {rect:?}");

    // Chromium focusing a page whose window does not have the keys (it does so for a page it
    // has just made) moves nothing.
    replay.borrow_mut().deliver(Event::PageFocused(3));
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "a page focused by Chromium alone keeps nothing");
    // A click in the first page gives it the keys: its window is key, and Chromium says so.
    replay.borrow_mut().world.key_page = Some(3);
    replay.borrow_mut().deliver(Event::PageFocused(3));
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    assert_eq!(last_show(&replay).unwrap().0, Some(3), "the focused page is the one placed first (the popup's)");
    assert!(last_show(&replay).unwrap().2.is_some(), "and the split stays");
    replay.borrow_mut().world.key_page = Some(4);
    replay.borrow_mut().deliver(Event::PageFocused(4));
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));

    // ⌘W closes the focused page; the other one takes the whole card.
    key(&mut rt, Key::Command('w'), true);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_none());
    assert_eq!(rt.state.b.current().active, Some(TabId(3)), "its partner stays on screen");
    let (main, rect, partner) = last_show(&replay).unwrap();
    assert_eq!((main, partner), (Some(3), None));
    assert!(near(rect, card_of(&rt, lointain::view::PAGE)), "full size again: {rect:?}");
    played_to_the_end(&replay, "split");
}

/// Dragging a tab from the sidebar onto the page: the page moves aside while the tab is over
/// the card's right half, and dropping it there makes the split.
#[test]
fn drag_a_tab_onto_the_page_to_split() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    // two-tabs.jsonl up to ⌘1 (the commands are the same), then the drop gives the second page
    // the keys.
    let mut steps: Vec<Step> = trace("two-tabs.jsonl").into_iter().take_while(|s| !matches!(s, Step::Sent(Command::Reload(_)))).collect();
    steps.push(Step::Sent(Command::FocusPage(4)));
    let (mut rt, replay) = app_with(steps, world, |_| {});
    open_from_bar(&mut rt, HOME);
    run_from_bar(&mut rt, NEXT);
    // Back to the first page; the second is dragged in from the sidebar.
    key(&mut rt, Key::Command('1'), true);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    let row = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("tab-4")).expect("the second tab's row").rect;
    let card = rt.state.slot.unwrap();
    let (x0, y0) = (row[0] + 40.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    let (x1, y1) = (card[0] + card[2] - 40.0, card[1] + card[3] / 2.0);
    let mut widths = vec![];
    for i in 1..=12 {
        let t = i as f32 / 12.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
        if rt.state.drop_preview.is_some() {
            let (_, rect, _) = last_show(&replay).unwrap();
            widths.push(rect[2]);
            // Each frame of the move, the page window and its card agree.
            assert!(near(rect, card_of(&rt, lointain::split::PANE_A)), "frame {i}: page {rect:?} vs card {:?}", card_of(&rt, lointain::split::PANE_A));
        }
    }
    let between = widths.iter().filter(|w| **w < card[2] as f64 - 12.0 && **w > card[2] as f64 / 2.0 + 2.0).count();
    assert!(between >= 2, "the page slides aside over several frames, not in one jump: {widths:?}");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(true)),
        "page windows ignore mouse events during a tab drag so AppKit hit-testing reaches the browser window",
    );
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Right)), "over the right edge");
    assert!(texts_in(&rt, lointain::split::DROP).iter().any(|t| t == "Lointain test next"), "the empty half names the tab");
    let (main, rect, partner) = last_show(&replay).unwrap();
    assert_eq!((main, partner), (Some(3), None));
    assert!(rect[2] < card[2] as f64 / 2.0 + 1.0, "the page moved into the left half: {rect:?}");
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
        "page windows take mouse events again once the drag ends",
    );
    assert_eq!(rt.state.drop_preview, None);
    let sp = rt.state.b.active_split().expect("dropped: a split");
    assert_eq!((sp.a, sp.b), (TabId(3), TabId(4)));
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "the dropped page has the keys");
    let (_, _, partner) = last_show(&replay).unwrap();
    assert_eq!(partner.map(|p| p.0), Some(3));

    // The divider between them: dragged 200 pt left, the left page narrows and the right one
    // takes the room; both page windows follow their cards.
    let div = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(lointain::split::DIVIDER)).expect("a divider between the pages").rect;
    let (dx0, dy0) = (div[0] + div[2] / 2.0, div[1] + div[3] / 2.0);
    rt.pointer_move(dx0, dy0);
    rt.pointer_down(dx0, dy0);
    for i in 1..=10 {
        rt.pointer_move(dx0 - 20.0 * i as f32, dy0);
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(true)),
        "page windows ignore mouse events while dragging the split divider",
    );
    rt.pointer_up(dx0 - 200.0, dy0);
    // One frame: the cards land with the pages, no easing behind them.
    rt.frame(1.0 / 60.0);
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
        "page windows take mouse events again once the divider is released",
    );
    let sp = rt.state.b.active_split().unwrap();
    let want = ((card[2] - 8.0) / 2.0 - 200.0) / (card[2] - 8.0) * 1000.0;
    assert!((sp.share as f32 - want).abs() <= 1.5, "share {} for a 200 pt drag (want about {want})", sp.share);
    let (_, rect, partner) = last_show(&replay).unwrap();
    assert!(near(rect, card_of(&rt, lointain::split::PANE_B)), "the right page sits on its card the same frame: {rect:?} vs {:?}", card_of(&rt, lointain::split::PANE_B));
    assert!(near(partner.unwrap().1, card_of(&rt, lointain::split::PANE_A)), "and the left one: {:?}", partner.unwrap().1);
    assert!(partner.unwrap().1[2] + 380.0 < rect[2], "the left page is narrower now");
    played_to_the_end(&replay, "drag-split");
}

/// A restored space with two tabs, the first on screen (made at Ready), the second not made yet.
fn two_restored(s: &mut State) {
    let sp = s.b.active_space;
    for u in [HOME, NEXT] {
        let id = s.b.new_tab(sp, &format!("http://{u}")).unwrap();
        s.b.tab_mut(id).unwrap().loading = false;
    }
    let first = s.b.current().tabs[0];
    s.b.select_tab(first).unwrap();
}

/// "Split with…" from the bar lists the space's other tab, picking it makes its page (it was
/// never shown) and shows both; "Separate split tabs" ends it and gives the keys back.
#[test]
fn split_with_from_the_bar() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: 3, url: format!("http://{HOME}") }),
        // "Split with…": the bar opens, then the pick.
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusPage(3)),
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusPage(3)),
        Step::Sent(C::CreateTab { tab: 4, url: format!("http://{NEXT}") }),
        Step::Sent(C::FocusPage(4)),
        // "Separate split tabs".
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusPage(4)),
        Step::Sent(C::FocusPage(4)),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, two_restored);
    settle(&mut rt);
    run_from_bar(&mut rt, "split with");
    assert!(rt.state.bar.open, "the command opens the bar again, to pick the tab");
    assert_eq!(rt.state.bar.mode, lointain::state::BarMode::SplitWith);
    let rows = rt.state.results();
    assert_eq!(rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), vec!["127.0.0.1"], "only the other tab of this space");
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("split");
    assert_eq!((sp.a, sp.b), (TabId(3), TabId(4)));
    let (main, _, partner) = last_show(&replay).unwrap();
    assert_eq!((main, partner.map(|p| p.0)), (Some(4), Some(3)));
    run_from_bar(&mut rt, "separate split");
    assert!(rt.state.b.active_split().is_none());
    assert_eq!(last_show(&replay).unwrap().2, None, "one page again");
    played_to_the_end(&replay, "split-with");
}

/// With one tab only there is nothing to pair: "Split with…" opens the new-tab-beside bar.
#[test]
fn split_with_a_single_tab_opens_a_new_one_beside() {
    let (mut rt, _replay) = app_with(vec![Step::Got(Event::Ready)], World::default(), |s| {
        let sp = s.b.active_space;
        s.b.new_tab(sp, &format!("http://{HOME}")).unwrap();
    });
    settle(&mut rt);
    rt.update(|s, tx| s.run(lointain_core::commands::Action::SplitWith, tx));
    assert_eq!(rt.state.bar.mode, lointain::state::BarMode::NewSplit);
    // And a split with no page on screen just shows the tab.
    let other = {
        let sp = rt.state.b.active_space;
        rt.state.b.new_tab(sp, &format!("http://{NEXT}")).unwrap()
    };
    let sp = rt.state.b.active_space;
    rt.state.b.spaces.iter_mut().find(|s| s.id == sp).unwrap().active = None;
    rt.update(move |s, _| s.split_with(other, lointain_core::Side::Right));
    assert_eq!(rt.state.b.current().active, Some(other));
}

/// A split restored from the session: at start both pages are made and placed side by side,
/// and Chromium focusing the second page as it makes it leaves the keys where they were.
#[test]
fn a_restored_split_makes_both_pages() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: 4, url: format!("http://{NEXT}") }),
        Step::Sent(C::CreateTab { tab: 3, url: format!("http://{HOME}") }),
        Step::Got(Event::PageFocused(3)),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        let (a, b) = (s.b.current().tabs[0], s.b.current().tabs[1]);
        s.b.split(a, b, lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)), "the keys stay on the page that had them");
    let (main, rect, partner) = last_show(&replay).unwrap();
    assert_eq!((main, partner.map(|p| p.0)), (Some(4), Some(3)), "both pages on screen");
    assert!(near(rect, card_of(&rt, lointain::split::PANE_B)));
    played_to_the_end(&replay, "restored-split");
}

/// A third tab dragged onto a split: while it hovers the right page, the left page stays on
/// screen in its place; dropped there, it takes the right page's place and the left one stays.
#[test]
fn a_tab_dropped_on_a_split_replaces_the_page_under_it() {
    use Command as C;
    const THIRD: &str = "127.0.0.1:47183/third.html";
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: 4, url: format!("http://{NEXT}") }),
        Step::Sent(C::CreateTab { tab: 3, url: format!("http://{HOME}") }),
        Step::Sent(C::CreateTab { tab: 5, url: format!("http://{THIRD}") }),
        Step::Sent(C::FocusPage(5)),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        let sp = s.b.active_space;
        let third = s.b.new_tab(sp, &format!("http://{THIRD}")).unwrap();
        s.b.tab_mut(third).unwrap().loading = false;
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);
    let row = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("tab-5")).expect("the third tab's row").rect;
    let card = rt.state.slot.unwrap();
    let (x0, y0) = (row[0] + 40.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    let (x1, y1) = (card[0] + card[2] * 0.8, card[1] + card[3] / 2.0);
    for i in 1..=12 {
        let t = i as f32 / 12.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.drop_preview.map(|p| p.1), Some(lointain_core::Side::Right));
    let (main, rect, partner) = last_show(&replay).unwrap();
    assert_eq!((main, partner), (Some(3), None), "the left page stays on screen while the right one's place is the zone");
    assert!(rect[0] < card[0] as f64 + 5.0 && rect[2] < card[2] as f64 / 2.0, "in its own place: {rect:?}");
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("still a split");
    assert_eq!((sp.a, sp.b), (TabId(3), TabId(5)), "the third tab took the right page's place");
    assert!(rt.state.b.current().split_of(TabId(4)).is_none());
    assert_eq!(rt.state.b.current().active, Some(TabId(5)));
    played_to_the_end(&replay, "replace-in-split");
}

/// Pulling a tab horizontally out of the sidebar moves the lifted card across the sidebar's right
/// edge (never locked at x = 10), then hands off cleanly to the page's directional drop preview.
#[test]
fn drag_a_tab_out_of_sidebar_moves_lifted_card_horizontally() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 3, url: format!("http://{HOME}") }),
    ];
    let (mut rt, _replay) = app_with(steps, world, two_restored);
    settle(&mut rt);
    let row = rect_of(&rt, "tab-4");
    let sidebar_w = rt.state.theme.layout.sidebar_width;
    let (x0, y0) = (row[0] + 40.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    // Pull rightwards toward the sidebar border (still inside the sidebar): the lifted card must
    // follow horizontally and extend across the sidebar edge.
    for x in [x0 + 30.0, x0 + 90.0, sidebar_w - 14.0] {
        rt.pointer_move(x, y0);
        rt.frame(1.0 / 60.0);
    }
    let lifted = rect_of(&rt, "lifted");
    assert!(lifted[0] > 60.0, "lifted card should move horizontally out of the sidebar rail, got {lifted:?}");
    assert!(lifted[0] + lifted[2] > sidebar_w, "lifted card should cross the sidebar's right edge ({sidebar_w}), got {lifted:?}");
    // Continue onto the page: lifted hands off to the directional drop preview.
    let card = rt.state.slot.unwrap();
    rt.pointer_move(card[0] + card[2] - 60.0, card[1] + card[3] / 2.0);
    for _ in 0..12 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Right)));
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("lifted") && !e.exiting), "lifted hands off once drop preview is active");
    assert!(texts_in(&rt, lointain::split::DROP).iter().any(|t| t == "Opens in right half"));
}

/// On a stacked (top/bottom) split, hovering the left side of the bottom pane previews Bottom and
/// dropping there replaces the bottom pane (not the top one as `side_at` would have done).
#[test]
fn a_tab_dropped_on_a_stacked_split_replaces_the_previewed_pane() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: 4, url: format!("http://{NEXT}") }),
        Step::Sent(C::CreateTab { tab: 3, url: format!("http://{HOME}") }),
        Step::Sent(C::CreateTab { tab: 5, url: format!("http://{THIRD}") }),
        Step::Sent(C::FocusPage(5)),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        let sp = s.b.active_space;
        let third = s.b.new_tab(sp, &format!("http://{THIRD}")).unwrap();
        s.b.tab_mut(third).unwrap().loading = false;
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Bottom).unwrap();
    });
    settle(&mut rt);
    let row = rect_of(&rt, "tab-5");
    let card = rt.state.slot.unwrap();
    let (x0, y0) = (row[0] + 40.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    // Left side of the bottom pane (where side_at would have returned Side::Left!).
    let (x1, y1) = (card[0] + 50.0, card[1] + card[3] * 0.72);
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.drop_preview, Some((TabId(5), lointain_core::Side::Bottom)));
    assert!(texts_in(&rt, lointain::split::DROP).iter().any(|t| t.starts_with("Replaces ")));
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("still a stacked split");
    assert_eq!((sp.a, sp.b), (TabId(3), TabId(5)), "the bottom pane was replaced, matching the preview");
    played_to_the_end(&replay, "replace-stacked-bottom");
}

/// Dragging one tab of an active split onto the opposite pane previews "Swap" and swaps them on drop.
#[test]
fn dragging_a_split_partner_onto_the_opposite_pane_swaps_the_split() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: 4, url: format!("http://{NEXT}") }),
        Step::Sent(C::CreateTab { tab: 3, url: format!("http://{HOME}") }),
        Step::Sent(C::FocusPage(4)),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);
    // Tab 4 is on the right (b); drag it onto the left pane (a).
    let row = rect_of(&rt, "tab-4");
    let card = rt.state.slot.unwrap();
    let (x0, y0) = (row[0] + 20.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    let (x1, y1) = (card[0] + card[2] * 0.2, card[1] + card[3] / 2.0);
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Left)));
    assert!(texts_in(&rt, lointain::split::DROP).iter().any(|t| t.ends_with(" moves right")));
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("still a split");
    assert_eq!((sp.a, sp.b), (TabId(4), TabId(3)), "the two panes swapped");
    played_to_the_end(&replay, "swap-in-split");
}

/// Dragging one half of a split row out into the sidebar list unsplits it, while releasing it
/// back onto its own split row keeps the split intact.
#[test]
fn dragging_a_split_tab_out_of_its_split_row_unsplits_it() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: 4, url: format!("http://{NEXT}") }),
        Step::Sent(C::CreateTab { tab: 3, url: format!("http://{HOME}") }),
        Step::Sent(C::FocusPage(4)),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);

    // Dragging tab 4 slightly inside its own split row and releasing keeps the split.
    let row = rect_of(&rt, "tab-4");
    let (x0, y0) = (row[0] + 20.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.pointer_move(x0 + 10.0, y0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x0 + 10.0, y0);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_some(), "releasing back on its own split row keeps the split");

    // Dragging tab 4 below the split row (into the sidebar list) unsplits it.
    let row = rect_of(&rt, "tab-4");
    let list = rect_of(&rt, "tab-list");
    let (x0, y0) = (row[0] + 20.0, row[1] + row[3] / 2.0);
    let (x1, y1) = (list[0] + 40.0, row[1] + row[3] + 40.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_none(), "dragging out of the split row unsplits the pair");
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4)]);
    played_to_the_end(&replay, "unsplit-by-drag");
}

/// Dragging a tab outside the browser window clears the preview, and bringing it back inside
/// resumes the drag and completes the split on drop.
#[test]
fn dragging_outside_the_window_and_returning_still_completes_the_split() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: 3, url: format!("http://{HOME}") }),
        Step::Sent(C::CreateTab { tab: 4, url: format!("http://{NEXT}") }),
        Step::Sent(C::FocusPage(4)),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, two_restored);
    settle(&mut rt);

    let row = rect_of(&rt, "tab-4");
    let card = rt.state.slot.unwrap();
    let (x0, y0) = (row[0] + 40.0, row[1] + row[3] / 2.0);
    let (x1, y1) = (card[0] + card[2] - 40.0, card[1] + card[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Right)));

    // Leave the browser window: preview clears, drag stays alive.
    rt.pointer_leave();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drop_preview, None);
    assert!(rt.state.drag.is_some(), "leaving the window keeps the drag active");

    // Return over the page's right half and release: preview resumes and drop splits.
    rt.pointer_move(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Right)));
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("returned drag still splits on drop");
    assert_eq!((sp.a, sp.b), (TabId(3), TabId(4)));
    played_to_the_end(&replay, "drag-leave-and-return");
}

/// Cancelling a drag (releasing outside the page/sidebar or pressing Escape) clears drop_preview.
#[test]
fn cancelling_a_drag_over_the_page_clears_drop_preview() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 3, url: format!("http://{HOME}") }),
    ];
    let (mut rt, _replay) = app_with(steps, world, two_restored);
    settle(&mut rt);
    let row = rect_of(&rt, "tab-4");
    let card = rt.state.slot.unwrap();
    let (x0, y0) = (row[0] + 40.0, row[1] + row[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    let (x1, y1) = (card[0] + card[2] * 0.8, card[1] + card[3] / 2.0);
    rt.pointer_move(x1, y1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Right)));
    // Move back to the toolbar (a nowhere target) and release: drag ends, drop_preview is gone.
    rt.pointer_move(120.0, 18.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(120.0, 18.0);
    settle(&mut rt);
    assert_eq!(rt.state.drag, None);
    assert_eq!(rt.state.drop_preview, None);
    assert_eq!(rt.state.preview_t, 0.0);
    assert!(rt.state.b.active_split().is_none());
}

/// Drifting right inside the sidebar still shows the reorder line and lands where shown; once at
/// the sidebar's pull-out boundary (no reorder line shown), releasing never silently reorders.
#[test]
fn drifting_right_inside_sidebar_never_mismatches_reorder_preview_and_drop() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world.clone(), three_tabs());
    settle(&mut rt);
    let before = rt.state.b.current().tabs.clone();
    // 1. Grab the third tab (TabId(5)), drift right to x=190 (normal wobble inside the 252pt
    // sidebar) over the first row: the reorder slot MUST still be marked, and dropping reorders.
    let first = rect_of(&rt, "tab-3");
    lift(&mut rt, "tab-5");
    rt.pointer_move(190.0, first[1] + 6.0);
    settle_held(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "rightward drift inside sidebar still marks reorder slot");
    rt.pointer_up(190.0, first[1] + 6.0);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs[0], TabId(5), "dropped at the marked slot");
    assert_ne!(rt.state.b.current().tabs, before);

    // 2. Now pull a tab to the pull-out boundary (x=244, within 14pt of the 252pt page edge):
    // no reorder slot is shown, and releasing there MUST NOT silently reorder the list.
    let order = rt.state.b.current().tabs.clone();
    lift(&mut rt, "tab-4");
    rt.pointer_move(244.0, first[1] + 6.0);
    settle_held(&mut rt);
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "pull-out boundary hides reorder slot");
    rt.pointer_up(244.0, first[1] + 6.0);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, order, "releasing in pull-out boundary never silently reorders");
}

/// Dropping a pinned tab onto the page pairs it with the active unpinned tab, and BOTH tabs stay
/// visible in the sidebar as a `pin_pair` tile (regression test for `None < Some(_)` hiding both).
#[test]
fn dropping_a_pin_on_the_page_keeps_both_tabs_in_the_sidebar() {
    use Command as C;
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: 3, url: format!("http://{HOME}") }),
        Step::Sent(C::CreateTab { tab: 4, url: format!("http://{NEXT}") }),
        Step::Sent(C::FocusPage(4)),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        // Pin tab 4 while tab 3 stays unpinned and active.
        s.b.pin(TabId(4)).unwrap();
    });
    settle(&mut rt);
    let card = rt.state.slot.unwrap();
    lift(&mut rt, "pin-4");
    let (x1, y1) = (card[0] + card[2] * 0.8, card[1] + card[3] / 2.0);
    rt.pointer_move(x1, y1);
    settle_held(&mut rt);
    assert_eq!(rt.state.drop_preview, Some((TabId(4), lointain_core::Side::Right)));
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    let sp = rt.state.b.active_split().expect("pinned tab dropped onto page makes a split");
    assert_eq!((sp.a, sp.b), (TabId(3), TabId(4)));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("split-3-4") && !e.exiting), "pinned+unpinned split pair stays visible in sidebar");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("pin-3") && !e.exiting), "unpinned partner appears in pin pair");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("pin-4") && !e.exiting), "pinned tab appears in pin pair");
    played_to_the_end(&replay, "pin-drop-split");
}

// ---- dragging tabs in the sidebar (drag.rs) ------------------------------------------------

const THIRD: &str = "127.0.0.1:47183/third.html";

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("no element keyed {key:?}")).rect
}

/// A point inside an element, as fractions of its width and height.
fn at(rt: &Runtime<State>, key: &str, fx: f32, fy: f32) -> (f32, f32) {
    let r = rect_of(rt, key);
    (r[0] + r[2] * fx, r[1] + r[3] * fy)
}

/// Presses on an element and moves far enough to lift it (a drag has begun when this returns).
fn lift(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = at(rt, key, 0.5, 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    for i in 1..=4 {
        rt.pointer_move(x + 3.0 * i as f32, y);
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.drag.is_some(), "moving 12 points from {key} lifts it");
}

/// Moves the lifted tab to a point (in a few steps, as a hand does) and lets go.
fn drop_at(rt: &mut Runtime<State>, (x, y): (f32, f32)) {
    let (sx, sy) = rt.pointer().unwrap();
    for i in 1..=4 {
        let t = i as f32 / 4.0;
        rt.pointer_move(sx + (x - sx) * t, sy + (y - sy) * t);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x, y);
    settle(rt);
    assert!(rt.state.drag.is_none(), "letting go ends the drag");
}

/// Frames pass while the tab stays held (the pointer does not move).
fn settle_held(rt: &mut Runtime<State>) {
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
}

/// The today list's tabs in the order the sidebar draws them, top to bottom.
fn drawn_order(rt: &Runtime<State>) -> Vec<u64> {
    let mut rows: Vec<(f32, u64)> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| Some((e.rect[1], e.key.as_deref()?.strip_prefix("tab-")?.parse().ok()?)))
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|r| r.1).collect()
}

fn three_tabs() -> impl FnOnce(&mut State) {
    session(&[HOME, NEXT, THIRD])
}

/// Dragging the last row onto the top half of the first puts it first. Chromium hears only that
/// the page on screen gets the keys back (the press gave them to the browser window).
#[test]
fn dragging_a_tab_reorders_it() {
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(5), Command::FocusPage(5)]), World::default(), three_tabs());
    settle(&mut rt);
    lift(&mut rt, "tab-5");
    let target = at(&rt, "tab-3", 0.5, 0.2);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(5), TabId(3), TabId(4)]);
    assert_eq!(drawn_order(&rt), vec![5, 3, 4]);
    assert_eq!(rt.state.b.current().active, Some(TabId(5)), "a reorder keeps the active tab");
    // And down again, onto the bottom half of the last row.
    lift(&mut rt, "tab-5");
    let target = at(&rt, "tab-4", 0.5, 0.8);
    drop_at(&mut rt, target);
    assert_eq!(drawn_order(&rt), vec![3, 4, 5]);
    played_to_the_end(&replay, "drag-reorder");
}

/// A press that wobbles a few points is a click: it selects the tab and moves nothing.
#[test]
fn a_wobble_is_still_a_click() {
    let steps = with(started(5, THIRD), &[Command::CreateTab { tab: 3, url: format!("http://{HOME}") }, Command::FocusPage(3)]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    let (x, y) = at(&rt, "tab-3", 0.5, 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x + 3.0, y + 2.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_none(), "under 6 points is no drag");
    rt.pointer_up(x + 3.0, y + 2.0);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4), TabId(5)]);
    played_to_the_end(&replay, "drag-wobble");
}

/// With nothing pinned, a drag shows a place to pin; dropping there pins the tab.
#[test]
fn dragging_into_pins_pins_it() {
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(5)]), World::default(), three_tabs());
    settle(&mut rt);
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("pin-zone")), "no pin zone until a drag");
    lift(&mut rt, "tab-4");
    assert!(texts_in(&rt, "pin-zone").is_empty(), "empty pin slot has no visible overlay text");
    assert!(
        rt.elements().iter().any(|e| e.key.as_deref() == Some("pin-zone") && e.label.as_deref() == Some("Drop here to pin")),
        "empty pin slot retains its accessible name"
    );
    let target = at(&rt, "pin-zone", 0.5, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.current().pinned, vec![TabId(4)]);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(5)]);
    assert!(rect_of(&rt, "pin-4")[2] > 0.0, "it shows as a tile");
    played_to_the_end(&replay, "drag-pin");
}

/// A pinned tile dragged onto a row leaves the pins and lands at that row's place.
#[test]
fn dragging_a_pin_out_unpins_it() {
    let pin_first = |s: &mut State| {
        three_tabs()(s);
        s.b.pin(TabId(3)).unwrap();
    };
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(5)]), World::default(), pin_first);
    settle(&mut rt);
    lift(&mut rt, "pin-3");
    let target = at(&rt, "tab-5", 0.5, 0.2);
    drop_at(&mut rt, target);
    assert!(rt.state.b.current().pinned.is_empty());
    assert_eq!(drawn_order(&rt), vec![4, 3, 5]);
    played_to_the_end(&replay, "drag-unpin");
}

/// Pinned tiles reorder by their halves: the leading half of a tile drops before it.
#[test]
fn dragging_pins_reorders_them() {
    let pin_two = |s: &mut State| {
        three_tabs()(s);
        s.b.pin(TabId(3)).unwrap();
        s.b.pin(TabId(4)).unwrap();
    };
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(5), Command::FocusPage(5)]), World::default(), pin_two);
    settle(&mut rt);
    lift(&mut rt, "pin-4");
    let target = at(&rt, "pin-3", 0.2, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.current().pinned, vec![TabId(4), TabId(3)]);
    // A tab from the list joins the pins between them.
    lift(&mut rt, "tab-5");
    let target = at(&rt, "pin-3", 0.2, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.current().pinned, vec![TabId(4), TabId(5), TabId(3)]);
    played_to_the_end(&replay, "drag-pins");
}

/// The page on screen dropped on Work's dot goes there: this space shows its neighbour (its page
/// is made and takes the keys), the tab is Work's selected one, and you stay where you were.
#[test]
fn dropping_on_a_space_moves_the_tab() {
    let steps = with(started(5, THIRD), &[Command::CreateTab { tab: 4, url: format!("http://{NEXT}") }, Command::FocusPage(4)]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    let home = rt.state.b.active_space;
    lift(&mut rt, "tab-5");
    // Over Work's horizontal dot (no expanding chips or visible labels; accessible name says where it goes).
    let (x, y) = at(&rt, "space-2", 0.5, 0.5);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    settle_held(&mut rt);
    assert!(texts_in(&rt, "space-2").is_empty(), "space dot has no visible label during drag");
    assert!(
        rt.elements().iter().any(|e| e.key.as_deref() == Some("space-2") && e.label.as_deref() == Some("Move to Work")),
        "Work dot retains accessible name Move to Work"
    );
    drop_at(&mut rt, (x, y));
    let work = lointain_core::SpaceId(2);
    assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, work);
    assert_eq!(rt.state.b.space(work).unwrap().tabs, vec![TabId(5)]);
    assert_eq!(rt.state.b.space(work).unwrap().active, Some(TabId(5)));
    assert_eq!(rt.state.b.active_space, home, "a drop does not switch space");
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    assert_eq!(drawn_order(&rt), vec![3, 4]);
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Moved to Work"));
    played_to_the_end(&replay, "drag-space");
}

/// A tab dropped on its own space's dot, or on its own place, changes nothing.
#[test]
fn dropping_where_it_was_changes_nothing() {
    let (mut rt, replay) = app_with(started(5, THIRD), World::default(), three_tabs());
    settle(&mut rt);
    let before = rt.state.b.clone();
    lift(&mut rt, "tab-4");
    let target = at(&rt, "space-1", 0.5, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b, before);
    lift(&mut rt, "tab-4");
    let target = at(&rt, "tab-4", 0.5, 0.8);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b, before);
    played_to_the_end(&replay, "drag-nowhere");
}

/// Escape while a tab is held puts it down where it was: nothing moves.
#[test]
fn escape_cancels_a_drag() {
    let (mut rt, replay) = app_with(started(5, THIRD), World::default(), three_tabs());
    settle(&mut rt);
    let before = rt.state.b.clone();
    lift(&mut rt, "tab-5");
    let (x, y) = at(&rt, "tab-3", 0.5, 0.2);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_some_and(|d| d.over.is_some()), "over a slot");
    settle_held(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "the slot is marked on screen");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(rt.state.drag.is_none(), "Escape ends the drag");
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(rt.state.b, before);
    played_to_the_end(&replay, "drag-escape");
}

/// From the bar, "Move tab to Work" does what dropping the tab on Work's dot does.
#[test]
fn moving_a_tab_to_a_space_from_the_bar() {
    let steps = with(started(5, THIRD), &[
        Command::ClosePopover,
        Command::FocusPage(5),
        Command::CreateTab { tab: 4, url: format!("http://{NEXT}") },
        Command::FocusPage(4),
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    run_from_bar(&mut rt, "move tab to work");
    let work = lointain_core::SpaceId(2);
    assert_eq!(rt.state.b.space(work).unwrap().tabs, vec![TabId(5)]);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    played_to_the_end(&replay, "bar-move");
}

/// Every point from the pins down through the list's rows says where a drop lands: no gap
/// between the pins, New tab, the divider and the rows drops nowhere or jumps to the end.
#[test]
fn no_dead_zone_between_the_pins_and_the_rows() {
    let pin_first = |s: &mut State| {
        three_tabs()(s);
        s.b.pin(TabId(3)).unwrap();
    };
    let (mut rt, replay) = app_with(started(5, THIRD), World::default(), pin_first);
    settle(&mut rt);
    lift(&mut rt, "tab-5");
    let top = rect_of(&rt, "pin-3");
    let last = rect_of(&rt, "tab-5");
    // Down the middle, and down the sidebar's left padding (between targets).
    for x in [top[0] + top[2] / 2.0, 4.0] {
        let mut y = top[1] + 2.0;
        let mut seen = vec![];
        while y < last[1] + last[3] - 2.0 {
            rt.pointer_move(x, y);
            rt.frame(1.0 / 60.0);
            let over = rt.state.drag.and_then(|d| d.over);
            assert!(over.is_some(), "a drop at x={x} y={y} would land nowhere");
            seen.push(over.unwrap());
            y += 1.0;
        }
        // Down the rows the slot only ever moves forward: it never falls back to the end and returns.
        let gaps: Vec<usize> = seen.iter().filter_map(|s| match s { lointain::drag::Spot::Gap { pinned: false, gap } => Some(*gap), _ => None }).collect();
        assert!(gaps.windows(2).all(|w| w[0] <= w[1]), "the slot jumps at x={x}: {gaps:?}");
    }
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    played_to_the_end(&replay, "drag-no-dead-zone");
}

/// Only the tab a drop just landed animates in: a space switch forgets it, so the rows the
/// switch brings in do not slide. (Rune's own removal fade of the old space's rows, about a
/// quarter second, predates drag and drop and is not this.)
#[test]
fn switching_space_forgets_the_landed_tab() {
    let steps = with(started(5, THIRD), &[Command::CreateTab { tab: 4, url: format!("http://{NEXT}") }, Command::FocusPage(4), Command::FocusPage(5)]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    lift(&mut rt, "tab-5");
    let target = at(&rt, "space-2", 0.5, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.landed, Some(TabId(5)));
    click_key(&mut rt, "space-2");
    assert_eq!(rt.state.landed, None, "a space switch forgets the landed tab");
    played_to_the_end(&replay, "switch-forgets-landed");
}

/// A pinned tab dropped on another space stays pinned there, at the end of its pins.
#[test]
fn a_pin_moved_to_a_space_stays_pinned() {
    let pin_first = |s: &mut State| {
        three_tabs()(s);
        s.b.pin(TabId(3)).unwrap();
    };
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(5)]), World::default(), pin_first);
    settle(&mut rt);
    lift(&mut rt, "pin-3");
    let target = at(&rt, "space-2", 0.5, 0.5);
    drop_at(&mut rt, target);
    let work = rt.state.b.space(lointain_core::SpaceId(2)).unwrap().clone();
    assert_eq!(work.pinned, vec![TabId(3)]);
    assert!(work.tabs.is_empty());
    played_to_the_end(&replay, "drag-pin-to-space");
}

/// Over the New tab row a drop goes to the top of today's tabs (that row's own slot), and the
/// bar offers moving the tab only to the other spaces.
#[test]
fn new_tab_row_takes_the_top_slot_and_the_bar_skips_this_space() {
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(5)]), World::default(), three_tabs());
    settle(&mut rt);
    let titles: Vec<String> = lointain::moves::commands(&rt.state).into_iter().map(|c| c.title).collect();
    assert_eq!(titles, vec!["Move tab to Work".to_string()]);
    lift(&mut rt, "tab-5");
    let (x, y) = at(&rt, "new-tab", 0.5, 0.5);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drag.and_then(|d| d.over), Some(lointain::drag::Spot::Gap { pinned: false, gap: 0 }));
    // Just above and below the row, in the gaps, too: each reached straight from the last row,
    // so no slot remembered from the row itself can stand in.
    let below = at(&rt, "tab-4", 0.5, 0.9);
    let half = rect_of(&rt, "new-tab")[3] / 2.0;
    for dy in [-(half + 5.0), half + 5.0] {
        rt.pointer_move(below.0, below.1);
        rt.frame(1.0 / 60.0);
        rt.pointer_move(x, y + dy);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.drag.and_then(|d| d.over), Some(lointain::drag::Spot::Gap { pinned: false, gap: 0 }), "at dy={dy}");
    }
    drop_at(&mut rt, (x, y));
    assert_eq!(rt.state.b.current().tabs, vec![TabId(5), TabId(3), TabId(4)]);
    played_to_the_end(&replay, "drag-new-tab-row");
}

/// Six tabs as tabs 3..=8, the last active, with the first `pins` of them pinned.
fn six_tabs(pins: usize) -> impl FnOnce(&mut State) {
    move |s: &mut State| {
        let space = s.b.active_space;
        for i in 0..6 {
            s.b.new_tab(space, &format!("http://127.0.0.1:47183/p{i}.html")).unwrap();
        }
        for i in 0..pins {
            s.b.pin(TabId(3 + i as u64)).unwrap();
        }
    }
}

/// With a full row of pins, holding a tab over them marks the slot without starting a new row:
/// nothing below the pins moves under the pointer.
#[test]
fn a_full_row_of_pins_does_not_push_the_list_down() {
    let (mut rt, replay) = app_with(started(8, "127.0.0.1:47183/p5.html"), World::default(), six_tabs(4));
    settle(&mut rt);
    let before = rect_of(&rt, "new-tab");
    lift(&mut rt, "tab-8");
    let (x, y) = at(&rt, "pin-3", 0.2, 0.5);
    rt.pointer_move(x, y);
    settle_held(&mut rt);
    assert_eq!(rt.state.drag.and_then(|d| d.over), Some(lointain::drag::Spot::Gap { pinned: true, gap: 0 }));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "the place is marked");
    assert_eq!(rect_of(&rt, "new-tab"), before, "the list stays where it was");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    played_to_the_end(&replay, "drag-full-pins");
}

/// A hand held still over the pins keeps its slot while the tiles slide apart to make room.
#[test]
fn a_still_hand_keeps_its_pin_slot() {
    let (mut rt, replay) = app_with(started(8, "127.0.0.1:47183/p5.html"), World::default(), six_tabs(3));
    settle(&mut rt);
    lift(&mut rt, "tab-8");
    let below = at(&rt, "new-tab", 0.5, 0.5);
    rt.pointer_move(below.0, below.1);
    rt.frame(1.0 / 60.0);
    let (x, y) = at(&rt, "pin-4", 0.4, 0.5);
    let mut seen = vec![];
    for i in 0..30 {
        rt.pointer_move(x + 0.25 * i as f32, y);
        rt.frame(1.0 / 60.0);
        seen.push(rt.state.drag.and_then(|d| d.over));
    }
    assert!(seen.windows(2).all(|w| w[0] == w[1]), "the slot moved under a still hand: {seen:?}");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    played_to_the_end(&replay, "drag-still-hand");
}

/// Letting go over the toolbar or the address is "never mind", even after passing over a slot.
#[test]
fn letting_go_on_the_toolbar_changes_nothing() {
    let (mut rt, replay) = app_with(started(5, THIRD), World::default(), three_tabs());
    settle(&mut rt);
    let before = rt.state.b.clone();
    lift(&mut rt, "tab-5");
    let over_top = at(&rt, "tab-3", 0.5, 0.2);
    rt.pointer_move(over_top.0, over_top.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_some_and(|d| d.over.is_some()));
    let address = at(&rt, "address", 0.5, 0.5);
    drop_at(&mut rt, address);
    assert_eq!(rt.state.b, before);
    // Over the address, then on into the sidebar's padding beside it: the slot passed earlier is
    // forgotten, so that is "never mind" too.
    lift(&mut rt, "tab-5");
    rt.pointer_move(over_top.0, over_top.1);
    rt.frame(1.0 / 60.0);
    let address = at(&rt, "address", 0.5, 0.5);
    rt.pointer_move(address.0, address.1);
    rt.frame(1.0 / 60.0);
    let padding = (4.0, rect_of(&rt, "address")[1] + rect_of(&rt, "address")[3] + 4.0);
    drop_at(&mut rt, padding);
    assert_eq!(rt.state.b, before);
    played_to_the_end(&replay, "drag-onto-toolbar");
}

/// A space switched by key while a tab is held, then a drop in that space's list: the tab lands
/// there and its page gets the keys.
#[test]
fn a_drop_after_switching_space_by_key_gives_the_page_the_keys() {
    let steps = with(started(5, THIRD), &[Command::FocusUi, Command::FocusPage(5)]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    lift(&mut rt, "tab-5");
    shortcut(&mut rt, &replay, "space.next");
    assert_eq!(rt.state.b.current().name, "Work");
    let target = at(&rt, "tab-list", 0.5, 0.3);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(5)]);
    assert_eq!(rt.state.b.current().active, Some(TabId(5)));
    played_to_the_end(&replay, "drag-switch-by-key");
}

/// The note after a move to another space undoes it: the tab goes back to its place and is the
/// page on screen again.
#[test]
fn a_move_to_a_space_can_be_undone_from_its_note() {
    let steps = with(started(5, THIRD), &[Command::CreateTab { tab: 4, url: format!("http://{NEXT}") }, Command::FocusPage(4), Command::FocusPage(5)]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    let before = rt.state.b.current().tabs.clone();
    lift(&mut rt, "tab-5");
    let target = at(&rt, "space-2", 0.5, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, lointain_core::SpaceId(2));
    click_label(&mut rt, "Undo the move");
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, before);
    assert_eq!(rt.state.b.current().active, Some(TabId(5)));
    assert!(rt.state.undo.is_none());
    played_to_the_end(&replay, "drag-undo");
}

/// Unpinning into an empty list marks the slot with a line, though there is no row to draw it on.
#[test]
fn an_empty_list_still_shows_where_a_tab_lands() {
    let all_pinned = |s: &mut State| {
        three_tabs()(s);
        for t in [3, 4, 5] {
            s.b.pin(TabId(t)).unwrap();
        }
    };
    let (mut rt, replay) = app_with(with(started(5, THIRD), &[Command::FocusPage(5)]), World::default(), all_pinned);
    settle(&mut rt);
    lift(&mut rt, "pin-4");
    let (x, y) = at(&rt, "tab-list", 0.5, 0.1);
    rt.pointer_move(x, y);
    settle_held(&mut rt);
    assert_eq!(rt.state.drag.and_then(|d| d.over), Some(lointain::drag::Spot::Gap { pinned: false, gap: 0 }));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "the slot is marked");
    drop_at(&mut rt, (x, y));
    assert_eq!(rt.state.b.current().tabs, vec![TabId(4)]);
    played_to_the_end(&replay, "drag-empty-list");
}

/// The lifted card stays inside the window on the left, crosses the sidebar's right edge when
/// pulled toward the page, and hands off to the page's drop preview once over the page.
#[test]
fn the_lifted_card_leaves_the_sidebar_and_hands_off_to_drop_preview() {
    let pin_middle = |s: &mut State| {
        three_tabs()(s);
        s.b.pin(TabId(4)).unwrap();
    };
    let (mut rt, replay) = app_with(started(5, THIRD), World::default(), pin_middle);
    settle(&mut rt);
    lift(&mut rt, "tab-3");
    let side = rect_of(&rt, "sidebar");
    // Left edge of the window: card never goes off-screen left.
    rt.pointer_move(4.0, 300.0);
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    assert!(card[0] >= 0.0, "the card stays inside the window on the left: {card:?}");
    // Pulled toward the right edge of the sidebar: the card crosses out of the sidebar.
    rt.pointer_move(240.0, 300.0);
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    assert!(card[0] + card[2] > side[0] + side[2], "the card crosses out of the sidebar {side:?}: {card:?}");
    // Over the page: lifted hands off to the directional drop preview.
    rt.pointer_move(600.0, 400.0);
    settle_held(&mut rt);
    assert!(rt.state.drop_preview.is_some());
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("lifted") && !e.exiting));
    // Back over a space chip: lifted returns inside the sidebar.
    rt.pointer_move(59.0, 834.0);
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    assert!(card[0] >= side[0] && card[0] + card[2] <= side[0] + side[2], "over space chip stays in sidebar: {card:?}");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(rt.state.drop_preview.is_none());
    // A pinned tile also crosses out of the sidebar and hands off to the drop preview.
    lift(&mut rt, "pin-4");
    rt.pointer_move(250.0, 400.0);
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    assert!(card[0] + card[2] > side[0] + side[2], "the pin's card crosses out of the sidebar: {card:?}");
    rt.pointer_move(700.0, 300.0);
    settle_held(&mut rt);
    assert!(rt.state.drop_preview.is_some());
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(rt.state.drop_preview.is_none());
    played_to_the_end(&replay, "drag-card-in-sidebar");
}

/// The only tab of a space moved to another: no page is left here, so the browser takes the keys.
#[test]
fn moving_the_last_tab_away_gives_the_browser_the_keys() {
    let steps = with(started(3, HOME), &[Command::FocusUi]);
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME]));
    settle(&mut rt);
    lift(&mut rt, "tab-3");
    let target = at(&rt, "space-2", 0.5, 0.5);
    drop_at(&mut rt, target);
    assert_eq!(rt.state.b.current().active, None);
    assert_eq!(rt.state.b.space(lointain_core::SpaceId(2)).unwrap().tabs, vec![TabId(3)]);
    played_to_the_end(&replay, "drag-last-tab-away");
}

/// The lifted card is under the hand, held where the hand took it (the row's middle, as `lift`
/// presses there), one frame after each move: no offset, no lag.
#[test]
fn the_lifted_card_keeps_up_with_the_hand() {
    let (mut rt, replay) = app_with(started(5, THIRD), World::default(), three_tabs());
    settle(&mut rt);
    lift(&mut rt, "tab-3");
    for y in [600.0, 300.0, 700.0] {
        rt.pointer_move(120.0, y);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        let card = rect_of(&rt, "lifted");
        let middle = card[1] + card[3] / 2.0;
        assert!((middle - y).abs() < 1.0, "the card's middle is at {middle}, the hand at {y}");
        assert!(card[0] <= 120.0 && 120.0 <= card[0] + card[2], "the hand at x=120 is off the card {card:?}");
    }
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    played_to_the_end(&replay, "drag-card-keeps-up");
}

/// Space dots keep their exact normal resting positions after a drop on a space (no chips), so
/// pressing the dot immediately follows the tab there. Undo from there puts it back, and the space
/// it leaves, now empty, gives the browser the keys.
#[test]
fn follow_the_tab_then_undo_from_its_new_space() {
    let steps = with(started(5, THIRD), &[
        Command::CreateTab { tab: 4, url: format!("http://{NEXT}") },
        Command::FocusPage(4),
        Command::FocusPage(5),
        Command::FocusUi,
    ]);
    let (mut rt, replay) = app_with(steps, World::default(), three_tabs());
    settle(&mut rt);
    let work_rest = rect_of(&rt, "space-2");
    lift(&mut rt, "tab-5");
    let target = at(&rt, "space-2", 0.5, 0.5);
    drop_at(&mut rt, target);
    assert!(texts_in(&rt, "space-2").is_empty(), "space dots stay icon-only after drop");
    assert_eq!(rect_of(&rt, "space-2"), work_rest, "Work dot stays at its exact resting position");
    click_key(&mut rt, "space-2");
    assert_eq!(rt.state.b.current().name, "Work");
    assert_eq!(rt.state.b.current().active, Some(TabId(5)));
    click_label(&mut rt, "Undo the move");
    settle(&mut rt);
    assert_eq!(rt.state.b.space(lointain_core::SpaceId(1)).unwrap().tabs, vec![TabId(3), TabId(4), TabId(5)]);
    assert_eq!(rt.state.b.current().active, None);
    played_to_the_end(&replay, "drag-follow-undo");
}

/// Undo after the tab's old list got shorter puts it at the end there, and the note goes.
#[test]
fn undo_after_the_old_list_shrank_puts_it_at_the_end() {
    let (mut rt, _replay) = app_with(started(5, THIRD), World::default(), three_tabs());
    settle(&mut rt);
    let home = rt.state.b.active_space;
    rt.state.drop_tab(TabId(5), lointain::drag::Spot::Space(lointain_core::SpaceId(2)));
    rt.state.b.close_tab(TabId(4)).unwrap();
    rt.state.undo_move();
    assert_eq!(rt.state.b.space(home).unwrap().tabs, vec![TabId(3), TabId(5)]);
    assert!(rt.state.toast.is_empty());
    assert!(rt.state.undo.is_none());
}

/// In a long list scrolled down, a drop lands where its line shows.
#[test]
fn a_drop_in_a_scrolled_list_lands_where_shown() {
    let urls: Vec<String> = (0..40).map(|i| format!("127.0.0.1:47183/t{i}.html")).collect();
    let refs: Vec<&str> = urls.iter().map(|s| s.as_str()).collect();
    let (mut rt, replay) = app_with(with(started(42, &urls[39]), &[Command::FocusPage(42)]), World::default(), session(&refs));
    settle(&mut rt);
    let list = rect_of(&rt, "tab-list");
    for _ in 0..10 {
        rt.pointer_move(list[0] + 50.0, list[1] + 100.0);
        rt.wheel(list[0] + 50.0, list[1] + 100.0, -120.0);
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    let visible = |rt: &Runtime<State>, id: u64| {
        let r = rect_of(rt, &format!("tab-{id}"));
        r[1] > list[1] + 20.0 && r[1] + r[3] < list[1] + list[3] - 20.0
    };
    let (from, onto) = ((3..=42).rev().find(|&i| visible(&rt, i)).unwrap(), (3..=42).find(|&i| visible(&rt, i)).unwrap() + 2);
    assert!(from > 20, "the list scrolled (lowest visible tab {from})");
    lift(&mut rt, &format!("tab-{from}"));
    let target = at(&rt, &format!("tab-{onto}"), 0.5, 0.2);
    drop_at(&mut rt, target);
    let tabs = &rt.state.b.current().tabs;
    let i = tabs.iter().position(|t| *t == TabId(from)).unwrap();
    assert_eq!(tabs[i + 1], TabId(onto), "dropped above tab {onto}: {tabs:?}");
    played_to_the_end(&replay, "drag-scrolled");
}

// ---- private browsing -------------------------------------------------------------------------

/// The private trace's pages (crates/app/tests/pages/cookie.html says in its title which cookie
/// its profile held as it loaded).
const COOKIE: &str = "127.0.0.1:47183/cookie.html";

/// ⇧⌘N as the keymap reads it.
fn private_key(rt: &mut Runtime<State>) {
    rt.key(KeyEvent { key: Key::Command('n'), mods: Mods { cmd: true, shift: true, ..Default::default() } });
    rt.frame(1.0 / 60.0);
}

/// Private browsing from end to end, against real Chromium's answers (private.jsonl): ⇧⌘N,
/// a private page that stores a cookie, a second private page, ⌘W twice (the last private page
/// closing ends the session), then a normal page of the same site, whose title says it saw no
/// cookie. Nothing of the private pages is left: not in history, the saved session, the reopen
/// list, the bar or the favicon folder.
#[test]
fn private_browsing_forgets_everything() {
    let (mut rt, replay) = app(trace("private.jsonl"));
    settle(&mut rt);
    let personal = rt.state.b.active_space;
    private_key(&mut rt);
    assert!(rt.state.b.in_private(), "⇧⌘N goes to a private space");
    assert!(texts(&rt).iter().any(|t| t == "PRIVATE"), "the sidebar says it is private");
    let set = format!("{COOKIE}?set=private");
    open_from_bar(&mut rt, &set);
    open_from_bar(&mut rt, HOME);
    let private: Vec<TabId> = rt.state.b.current().ordered().collect();
    assert_eq!(private.len(), 2, "both pages opened in the private space");
    assert!(private.iter().all(|t| rt.state.b.is_private(*t)));
    assert_eq!(rt.state.b.tab(private[0]).map(|t| t.title.as_str()), Some("cookie: none"), "the private jar starts empty");
    assert!(rt.state.history.is_empty(), "private pages never reach history: {:?}", rt.state.history);
    let saved = lointain_core::session::save(&rt.state.b, &rt.state.history);
    assert!(saved.spaces.iter().all(|s| s.tabs.is_empty() && s.pinned.is_empty()), "the saved session holds no private tab: {saved:?}");

    shortcut(&mut rt, &replay, "tab.close");
    assert!(rt.state.b.in_private(), "one private page left: still private");
    shortcut(&mut rt, &replay, "tab.close");
    assert!(rt.state.b.private_space().is_none(), "the last private page closing ends private browsing");
    assert_eq!(rt.state.b.active_space, personal, "and goes back where it was opened from");
    assert!(rt.state.closed.is_empty(), "⇧⌘T cannot bring a private page back: {:?}", rt.state.closed);
    assert!(texts(&rt).iter().any(|t| t.starts_with("Private browsing ended")), "it says so: {:?}", texts(&rt));

    open_from_bar(&mut rt, COOKIE);
    let normal = rt.state.b.current().active.unwrap();
    assert!(!rt.state.b.is_private(normal));
    assert_eq!(rt.state.b.tab(normal).map(|t| t.title.as_str()), Some("cookie: none"), "a normal page never sees the private cookie");
    let urls: Vec<&str> = rt.state.history.iter().map(|h| h.url.as_str()).collect();
    assert_eq!(urls, vec![format!("http://{COOKIE}").as_str()], "history holds only the normal page");
    rt.state.bar.query = rune::TextEdit::new("home");
    assert!(rt.state.results().iter().all(|i| !i.subtitle.contains("home.html") && !i.title.contains("Lointain test home")), "the bar does not offer the private page");
    assert!(!rt.state.dir.join("favicons").exists() || std::fs::read_dir(rt.state.dir.join("favicons")).unwrap().next().is_none(), "no icon was kept");
    played_to_the_end(&replay, "private");
}

/// A link a private page opens in a new tab (target=_blank) is private too, and "End private
/// browsing" from the bar closes every private page at once.
#[test]
fn a_private_pages_new_tab_is_private_and_ending_closes_all() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreatePrivateTab { tab: 4, url: format!("http://{HOME}") }),
        Step::Sent(Command::FocusPage(4)),
        Step::Sent(Command::CreatePrivateTab { tab: 5, url: format!("http://{NEXT}") }),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(4)),
        Step::Sent(Command::CloseTab(4)),
        Step::Sent(Command::CloseTab(5)),
        Step::Sent(Command::EndPrivate),
        Step::Sent(Command::FocusUi),
    ];
    let (mut rt, replay) = app(steps);
    settle(&mut rt);
    private_key(&mut rt);
    open_from_bar(&mut rt, HOME);
    deliver(&mut rt, &replay, Event::OpenTab { from: 4, url: format!("http://{NEXT}"), foreground: false, private: true });
    assert!(rt.state.b.is_private(TabId(5)), "the page's new tab joined the private space");
    key(&mut rt, Key::Command('t'), true);
    for c in "end private".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.b.private_space().is_none());
    assert!(rt.state.b.tabs.is_empty(), "every private page closed");
    played_to_the_end(&replay, "private-end-from-bar");
}

/// ⇧⌘↵ in the bar opens the choice as a private page from a normal space; a link from another
/// app while you are in private browsing opens in the space you came from, not privately.
#[test]
fn open_privately_from_the_bar_and_outside_links_stay_normal() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreatePrivateTab { tab: 4, url: format!("http://{HOME}") }),
        Step::Sent(Command::FocusPage(4)),
        Step::Sent(Command::CreateTab { tab: lointain_engine::LINK_PREVIEW_BASE, url: format!("http://{NEXT}") }),
        Step::Sent(Command::FocusPage(lointain_engine::LINK_PREVIEW_BASE)),
        Step::Sent(Command::Activate),
        Step::Sent(Command::PromoteTab { from: lointain_engine::LINK_PREVIEW_BASE, to: 5 }),
        Step::Sent(Command::FocusPage(5)),
        Step::Sent(Command::Activate),
    ];
    let (mut rt, replay) = app(steps);
    settle(&mut rt);
    let personal = rt.state.b.active_space;
    key(&mut rt, Key::Command('t'), true);
    for c in HOME.chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    rt.key(KeyEvent { key: Key::Enter, mods: Mods { cmd: true, shift: true, ..Default::default() } });
    settle(&mut rt);
    assert!(rt.state.b.in_private() && rt.state.b.is_private(TabId(4)), "⇧⌘↵ opened it privately");
    assert!(rt.state.history.is_empty(), "and kept it out of history");
    deliver(&mut rt, &replay, Event::OpenUrl(format!("http://{NEXT}")));
    assert!(rt.state.quick_preview.is_some(), "an outside HTTP(S) link opens in a normal lightweight window");
    assert!(rt.state.b.in_private(), "private browsing stays isolated and undisturbed");
    rt.state.promote_quick_preview(&mut rune::Tx::default());
    settle(&mut rt);
    assert_eq!(rt.state.b.active_space, personal, "promoting an outside link goes to the normal space");
    assert!(!rt.state.b.is_private(TabId(5)));
    assert!(rt.state.b.private_space().is_some(), "the private session stays open meanwhile");
    played_to_the_end(&replay, "open-privately");
}

/// What the bar offers around private browsing: no "Private" space beside the command; inside,
/// no command that only steps back out; "End private browsing" only when the words ask to end
/// (never the top hit for "priv"), and never with no session; outside, with a session open,
/// "Back to private browsing" with its tab count. No ⇧⌘↵ hint inside.
#[test]
fn the_bar_around_private_browsing() {
    use lointain_core::commands::{Action, Target};
    let (mut rt, _replay) = app(vec![Step::Got(Event::Ready)]);
    settle(&mut rt);
    let titles = |rt: &mut Runtime<State>, q: &str| {
        rt.state.bar.query = rune::TextEdit::new(q);
        rt.state.results().into_iter().map(|i| (i.title, i.target)).collect::<Vec<_>>()
    };
    let none = titles(&mut rt, "end private");
    assert!(none.iter().all(|(_, t)| *t != Target::Action(Action::EndPrivate)), "no session, nothing to end: {none:?}");
    let s = &mut rt.state;
    let (p, _) = s.b.open_private("Private");
    s.b.new_tab(p, "https://a.example/").unwrap();
    let inside = titles(&mut rt, "priv");
    assert!(inside.iter().all(|(_, t)| *t != Target::Space(p)), "no Private space row: {inside:?}");
    assert!(inside.iter().all(|(_, t)| *t != Target::Action(Action::NewPrivate)), "inside, no step-out command: {inside:?}");
    assert!(inside.iter().all(|(_, t)| *t != Target::Action(Action::EndPrivate)), "\"priv\" never offers to end: {inside:?}");
    let end = titles(&mut rt, "end");
    assert!(end.iter().any(|(_, t)| *t == Target::Action(Action::EndPrivate)), "\"end\" offers it: {end:?}");
    rt.state.bar.open = true;
    rt.state.bar.query = rune::TextEdit::new("x");
    rt.frame(1.0 / 60.0);
    assert!(!texts(&rt).iter().any(|t| t == "⇧⌘↵"), "inside, everything opens privately already: no ⇧⌘↵ hint");
    rt.state.bar.open = false;
    let personal = rt.state.b.spaces[0].id;
    rt.state.b.switch_space(personal).unwrap();
    let outside = titles(&mut rt, "private");
    let back = outside.iter().find(|(_, t)| *t == Target::Action(Action::NewPrivate)).expect("the command is there");
    assert_eq!(back.0, "Back to private browsing", "outside, it says it goes back to the open session");
    assert!(outside.iter().all(|(_, t)| *t != Target::Space(p)));
    // No tab moves across the private line, so the bar offers no such move, either way.
    rt.state.b.new_tab(personal, "https://n.example/").unwrap();
    let moves = titles(&mut rt, "move tab");
    assert!(moves.iter().all(|(t, _)| t != "Move tab to Private"), "{moves:?}");
    rt.state.b.switch_space(p).unwrap();
    let moves = titles(&mut rt, "move tab");
    assert!(moves.iter().all(|(t, _)| !t.starts_with("Move tab to")), "inside, no move out: {moves:?}");
}

/// Every way in and out of private browsing, and where the keys go each time: ⇧⌘N in (no page:
/// the browser), the start screen's "Go anywhere, privately", ⇧⌘N out (to the page you left)
/// and back in (to the private page), End in the sidebar (closes it, back to your page), Delete
/// this space inside (ends it too), and ⇧⌘↵ on a command (runs it as Enter would).
#[test]
fn every_way_in_and_out_of_private_browsing() {
    let (home, next) = (format!("http://{HOME}"), format!("http://{NEXT}"));
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreateTab { tab: 3, url: home.clone() }),
        Step::Sent(Command::FocusPage(3)),
        // ⇧⌘N: an empty private space, the browser keeps the keys
        Step::Sent(Command::FocusUi),
        // "Go anywhere, privately", then a page
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreatePrivateTab { tab: 5, url: next.clone() }),
        Step::Sent(Command::FocusPage(5)),
        // ⇧⌘N out, ⇧⌘N back in
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::FocusPage(5)),
        // End
        Step::Sent(Command::CloseTab(5)),
        Step::Sent(Command::EndPrivate),
        Step::Sent(Command::FocusPage(3)),
        // ⇧⌘N, then Delete this space inside
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::EndPrivate),
        Step::Sent(Command::FocusPage(3)),
        // ⇧⌘↵ on "Colour and transparency"
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(3)),
    ];
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, HOME);
    let personal = rt.state.b.active_space;
    private_key(&mut rt);
    assert!(rt.state.b.in_private());
    click_key(&mut rt, "private-go");
    assert!(rt.state.bar.open, "the start screen's button opens the bar");
    for c in NEXT.chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.b.is_private(TabId(5)));
    private_key(&mut rt);
    assert_eq!(rt.state.b.active_space, personal, "⇧⌘N inside steps back out");
    private_key(&mut rt);
    assert!(rt.state.b.in_private(), "and back in, to the same session");
    click_key(&mut rt, "private-end");
    settle(&mut rt);
    assert!(rt.state.b.private_space().is_none(), "End ends it");
    assert_eq!(rt.state.b.active_space, personal);
    private_key(&mut rt);
    shortcut(&mut rt, &replay, "space.delete");
    assert!(rt.state.b.private_space().is_none(), "Delete this space inside ends private browsing");
    assert!(rt.state.b.spaces.len() == 2, "and deletes no normal space");
    assert!(!rt.state.appearance_open);
    key(&mut rt, Key::Command('t'), true);
    for c in "colour and transparency".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    rt.key(KeyEvent { key: Key::Enter, mods: Mods { cmd: true, shift: true, ..Default::default() } });
    settle(&mut rt);
    assert!(rt.state.appearance_open, "⇧⌘↵ on a command runs it");
    assert!(rt.state.b.private_space().is_none(), "and opens no private space");
    played_to_the_end(&replay, "every-way-in-and-out");
}

/// With several private tabs, End asks first ("Close 2?") and a second click ends it; ⇧⌘N
/// out of an empty private space ends it quietly, leaving no session behind; the ending counts
/// every page the session opened, even when the last was closed by hand.
#[test]
fn end_asks_with_several_tabs_and_an_empty_session_does_not_linger() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        // ⇧⌘N in (empty), ⇧⌘N out: ended, back to the browser, no page
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::EndPrivate),
        Step::Sent(Command::FocusUi),
        // ⇧⌘N again: a new session (space 4), two pages
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreatePrivateTab { tab: 5, url: format!("http://{HOME}") }),
        Step::Sent(Command::FocusPage(5)),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(5)),
        Step::Sent(Command::CreatePrivateTab { tab: 6, url: format!("http://{NEXT}") }),
        Step::Sent(Command::FocusPage(6)),
        Step::Sent(Command::CloseTab(5)),
        Step::Sent(Command::CloseTab(6)),
        Step::Sent(Command::EndPrivate),
        Step::Sent(Command::FocusUi),
    ];
    let (mut rt, replay) = app(steps);
    settle(&mut rt);
    private_key(&mut rt);
    private_key(&mut rt);
    assert!(rt.state.b.private_space().is_none(), "stepping out of an empty private space ends it");
    assert!(!texts(&rt).iter().any(|t| t.starts_with("Private browsing ended")), "quietly");
    private_key(&mut rt);
    open_from_bar(&mut rt, HOME);
    open_from_bar(&mut rt, NEXT);
    click_key(&mut rt, "private-end");
    settle(&mut rt);
    assert!(rt.state.b.private_space().is_some(), "one click with two tabs only asks");
    assert!(texts_in(&rt, "private-end").iter().any(|t| t == "Close 2?"), "and says what it will do: {:?}", texts_in(&rt, "private-end"));
    click_key(&mut rt, "private-end");
    settle(&mut rt);
    assert!(rt.state.b.private_space().is_none(), "the second click ends it");
    assert!(texts(&rt).iter().any(|t| t.contains("2 pages closed")), "{:?}", texts(&rt));
    played_to_the_end(&replay, "end-asks");
}

/// ⌘N makes a new space and goes to it, as ⇧⌘N makes the private one; the bar shows ⌘N beside
/// "New space".
#[test]
fn cmd_n_makes_a_new_space() {
    let (mut rt, replay) = app(vec![Step::Got(Event::Ready), Step::Sent(Command::SetColorScheme(None))]);
    settle(&mut rt);
    let before = rt.state.b.spaces.len();
    key(&mut rt, Key::Command('n'), true);
    settle(&mut rt);
    assert_eq!(rt.state.b.spaces.len(), before + 1, "⌘N made a space");
    assert_eq!(rt.state.b.current().name, "Space 3");
    assert!(!rt.state.b.in_private(), "a normal one");
    // Open the bar's view on "new space" without ⌘T, which would talk to the page.
    rt.update(|s, _| {
        s.bar.open = true;
        s.bar.query = rune::TextEdit::new("new space");
    });
    settle(&mut rt);
    let at = rt.state.results().iter().position(|i| i.title == "New space").expect("New space is offered");
    let caps = texts_in(&rt, &format!("result-keys-{at}"));
    assert!(caps.iter().any(|t| t == "⌘N"), "the bar shows the key beside it: {caps:?}");
    played_to_the_end(&replay, "cmd-n");
}

/// Quick new tab with search: multi-word queries put Search on top even over matching tabs,
/// single-word prefix matches keep the tab on top with Search second, inline completion opens
/// the completed host, and debounced suggestions appear under the search row without shifting
/// what Enter runs.
#[test]
fn quick_new_tab_search_completion_and_suggestions() {
    use std::time::{Duration, Instant};

    let search_url = lointain_core::url::search_url(&Config::default().search.url, "rust async");
    let suggestion_url = lointain_core::url::search_url(&Config::default().search.url, "rust async trait");
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 3, url: "https://rust-lang.github.io/async-book/".into() }),
        // Multi-word search "rust async" opens search URL even with matching tab and history.
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::CreateTab { tab: 4, url: search_url }),
        Step::Sent(Command::FocusPage(4)),
        // Single-word "rust" matches the open tab first and switches to it.
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(4)),
        Step::Sent(Command::FocusPage(3)),
        // Inline completion "gi" -> Enter opens https://github.com.
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::CreateTab { tab: 5, url: "https://github.com".into() }),
        Step::Sent(Command::FocusPage(5)),
        // Typing "rust async", waiting for suggestions, pressing Down + Enter opens the suggestion search.
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(5)),
        Step::Sent(Command::CreateTab { tab: 6, url: suggestion_url }),
        Step::Sent(Command::FocusPage(6)),
    ];

    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        let sp = s.b.active_space;
        let id = s.b.new_tab(sp, "https://rust-lang.github.io/async-book/").unwrap();
        s.b.tab_mut(id).unwrap().title = "Rust async book — Asynchronous Programming".into();
        for i in 0..5 {
            lointain_core::session::visit(&mut s.history, "https://github.com/anomalyco/rune", "rune", 10 + i, 1000);
        }
        lointain_core::session::visit(&mut s.history, "https://docs.rs/tokio", "Rust async tutorial — Tokio", 20, 1000);
        s.suggester = Some(lointain::suggest::Suggester::with_fetcher(Duration::from_millis(15), || {}, |_url, q| {
            vec![format!("{q} trait"), format!("{q} await")]
        }));
    });
    settle(&mut rt);

    // 1. Multi-word search goes first.
    run_from_bar(&mut rt, "rust async");

    // 2. Single-word query defaults to Search first, with matching open tab directly below (Down + Enter switches to it).
    key(&mut rt, Key::Command('t'), true);
    for c in "rust".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    let rows = rt.state.results();
    assert_eq!(rows[0].kind, lointain_core::commands::Kind::Search);
    assert_eq!(rows[1].kind, lointain_core::commands::Kind::Tab);
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));

    // 3. Inline completion "gi" completes github.com and Enter opens https://github.com.
    key(&mut rt, Key::Command('t'), true);
    for c in "gi".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    assert_eq!(rt.state.inline_completion().map(|c| c.suffix), Some("thub.com".into()));
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);

    // 4. Suggestions arrive after debounce under the search row; Down + Enter opens the suggestion.
    key(&mut rt, Key::Command('t'), true);
    for c in "rust async".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) && rt.state.bar.suggestions.is_empty() {
        std::thread::sleep(Duration::from_millis(5));
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.bar.suggestions, vec!["rust async trait", "rust async await"]);
    let bar_texts = texts_in(&rt, "bar");
    assert!(bar_texts.iter().any(|t| t == "rust async trait"), "suggestion rendered in bar: {bar_texts:?}");
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);

    played_to_the_end(&replay, "quick-new-tab-search");
}

/// Tab follow-ups for Empty-bar Search and Command rows through the full replay loop:
/// - Empty bar -> Tab -> "goog" -> Enter -> "rust async" -> Enter searches Google;
/// - Empty bar -> Tab -> "split" -> Enter -> "cats" -> Enter opens DuckDuckGo beside the active tab;
/// - Empty bar -> Tab -> "goog" -> Enter -> "secret" -> ⇧⌘↵ searches Google in private browsing;
/// - Empty bar -> Tab -> "cats" -> Down -> Enter (private fallback) opens privately;
/// - Empty bar -> Tab -> "priv" -> Enter -> "rust async" -> Enter searches privately in a private tab;
/// - Command ("new space") -> Tab -> "Design" -> Enter creates and switches to "Design";
/// - Command ("delete this space") -> Tab -> Enter deletes "Design" and returns to Personal.
#[test]
fn tab_followups_for_query_and_commands() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        // 1. Empty bar -> Tab -> Google -> "rust async"
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreateTab { tab: 3, url: "https://www.google.com/search?q=rust+async".into() }),
        Step::Sent(Command::FocusPage(3)),
        // 2. Empty bar -> Tab -> Search in a split -> "cats" -> Enter (opens beside tab 3)
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::CreateTab { tab: 4, url: "https://duckduckgo.com/?q=cats".into() }),
        Step::Sent(Command::FocusPage(4)),
        // 3. Empty bar -> Tab -> Google -> "secret" -> ⇧⌘↵ (private search on Google)
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(4)),
        Step::Sent(Command::CreatePrivateTab { tab: 6, url: "https://www.google.com/search?q=secret".into() }),
        Step::Sent(Command::FocusPage(6)),
        // 4. Empty bar -> Tab -> Private -> "rust async" (inside private already)
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(6)),
        Step::Sent(Command::CreatePrivateTab { tab: 7, url: "https://duckduckgo.com/?q=rust+async".into() }),
        Step::Sent(Command::FocusPage(7)),
        // 5. Command -> New space "Design"
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(7)),
        Step::Sent(Command::FocusUi),
        // 6. Empty bar -> Tab -> "cats" -> Down (private fallback row) -> Enter
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreatePrivateTab { tab: 9, url: "https://duckduckgo.com/?q=cats".into() }),
        Step::Sent(Command::FocusPage(9)),
        // 7. Switch back to Design -> Command -> Delete "Design" (confirmed via Tab follow-up)
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(9)),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
    ];

    let (mut rt, replay) = app(steps);
    settle(&mut rt);

    // 1. Empty bar -> Tab -> Google -> type "rust async" -> Enter.
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Tab, false);
    for c in "goog".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    for c in "rust async".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);

    // 2. Empty bar -> Tab -> Search in a split -> type "cats" -> Enter.
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Tab, false);
    for c in "split".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    for c in "cats".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_some(), "Search in a split must pair the new search beside the active tab");

    // 3. Empty bar -> Tab -> Google -> type "secret" -> ⇧⌘↵ (private search on any engine).
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Tab, false);
    for c in "goog".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    for c in "secret".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    rt.key(rune::KeyEvent { key: Key::Enter, mods: rune::Mods { cmd: true, shift: true, ..Default::default() } });
    settle(&mut rt);
    assert!(rt.state.b.in_private(), "⇧⌘↵ in SearchQuery must open in private browsing");

    // 4. Empty bar -> Tab -> "rust async" -> Enter (inside private browsing).
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Tab, false);
    for c in "rust async".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.b.in_private());

    // 5. Command follow-up -> New space "Design".
    key(&mut rt, Key::Command('t'), true);
    for c in "new space".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Tab, false);
    for c in "Design".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().name, "Design");

    // 6. Empty bar -> Tab -> "cats" -> Down (private fallback row) -> Enter opens privately.
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Tab, false);
    for c in "cats".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.b.in_private(), "picker private fallback row must open in private browsing");

    // 7. Return to Design via Space switch (↓ Enter below default Web Search), then Command follow-up -> Delete "Design" confirmed.
    key(&mut rt, Key::Command('t'), true);
    for c in "Design".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().name, "Design");

    key(&mut rt, Key::Command('t'), true);
    for c in "delete this space".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Tab, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_ne!(rt.state.b.current().name, "Design");

    played_to_the_end(&replay, "tab-followups");
}

/// Hovering the bottom half of a split row draws the insert line between the split row and the
/// Dragging a tab past a split row opens a slot cleanly after BOTH split tabs (never between
/// them), and dragging onto the split row itself opens the slot before both split tabs.
#[test]
fn dragging_past_a_split_row_shows_insert_line_and_lands_after_both_tabs() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(6, THIRD), world, |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
        s.b.select_tab(TabId(6)).unwrap();
    });
    settle(&mut rt);
    // Dragging tab-6 onto tab-5 (the row right after split-3-4) lands after both split tabs.
    lift(&mut rt, "tab-6");
    let target = at(&rt, "tab-5", 0.5, 0.5);
    rt.pointer_move(target.0, target.1);
    settle_held(&mut rt);
    assert!(
        rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting),
        "dragging onto the row after a split must draw an open slot"
    );
    rt.pointer_up(target.0, target.1);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4), TabId(6), TabId(5)], "landed cleanly after both split tabs");

    // Dragging tab-6 onto split-3-4 itself opens the slot at index 0 and lands before both tabs.
    lift(&mut rt, "tab-6");
    let target = at(&rt, "split-3-4", 0.5, 0.5);
    rt.pointer_move(target.0, target.1);
    settle_held(&mut rt);
    assert!(
        rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting),
        "dragging onto a split row must open the slot before it"
    );
    rt.pointer_up(target.0, target.1);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(6), TabId(3), TabId(4), TabId(5)], "landed cleanly before both split tabs");
}

/// When a non-adjacent split hides the last entry of `sp.tabs`, hovering the bottom half of the
/// last visible row still draws the bottom insert line and drops at the end of the list.
#[test]
fn dragging_to_bottom_of_list_with_non_adjacent_split_shows_insert_line() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(6, THIRD), world, |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.pin(TabId(6)).unwrap();
        // Split tabs 3 and 5 (indices 0 and 2), so tab 4 (index 1) is the last visible row.
        s.b.split(TabId(3), TabId(5), lointain_core::Side::Right).unwrap();
        s.b.select_tab(TabId(6)).unwrap();
    });
    settle(&mut rt);
    lift(&mut rt, "pin-6");
    let target = at(&rt, "tab-4", 0.5, 0.85);
    rt.pointer_move(target.0, target.1);
    settle_held(&mut rt);
    assert!(
        rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting),
        "bottom half of last visible row must draw bottom insert line even when raw last tab is hidden in a split"
    );
    rt.pointer_up(target.0, target.1);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs.last(), Some(&TabId(6)));
}

/// With a split pair among the pins, releasing one of the pair's tabs back onto its own `pin_pair`
/// cell keeps the split intact, and dragging another pin onto the pair's left half reorders it to 0.
#[test]
fn pinned_split_pair_maps_pin_slots_and_refuses_self_drop() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world, |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.pin(TabId(3)).unwrap();
        s.b.pin(TabId(4)).unwrap();
        s.b.pin(TabId(5)).unwrap();
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);
    // 1. Wobbling/dragging pin-3 inside its own pin_pair cell and releasing must keep the split.
    let pair_rect = rect_of(&rt, "split-3-4");
    let (x0, y0) = (pair_rect[0] + 14.0, pair_rect[1] + pair_rect[3] / 2.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    rt.pointer_move(x0 + 10.0, y0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_some());
    rt.pointer_up(x0 + 10.0, y0);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_some(), "self-drop on pin_pair keeps the split");

    // 2. Dragging pin-5 (2nd visual cell, raw index 2) onto the left half of split-3-4 moves it to 0.
    lift(&mut rt, "pin-5");
    let target = (pair_rect[0] + 10.0, pair_rect[1] + pair_rect[3] / 2.0);
    rt.pointer_move(target.0, target.1);
    settle_held(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "pin slot shown");
    rt.pointer_up(target.0, target.1);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().pinned, vec![TabId(5), TabId(3), TabId(4)]);
}

/// The right edge of a tab row (x=240, inside the 10..242 row) and the rightmost edge of a space
/// chip both accept drops with no dead zone.
#[test]
fn right_edge_of_tab_row_and_space_chip_accepts_drops_with_no_dead_zone() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world.clone(), three_tabs());
    settle(&mut rt);
    let first = rect_of(&rt, "tab-3");
    lift(&mut rt, "tab-5");
    rt.pointer_move(240.0, first[1] + 6.0);
    settle_held(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "right edge of tab row still shows reorder slot");
    rt.pointer_up(240.0, first[1] + 6.0);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs[0], TabId(5));

    // Drop on the far right of the Work space chip.
    lift(&mut rt, "tab-4");
    let chip = rect_of(&rt, "space-2");
    let (cx, cy) = (chip[0] + chip[2] - 2.0, chip[1] + chip[3] / 2.0);
    drop_at(&mut rt, (cx, cy));
    assert_eq!(rt.state.b.tab(TabId(4)).unwrap().space, lointain_core::SpaceId(2), "space chip right edge accepts drop");
}

/// Dragging the active tab (which shows the 256pt "Already on screen" pill) to the far right or
/// bottom of the window keeps the lifted card wholly inside the window bounds.
#[test]
fn lifted_card_stays_inside_window_bounds_at_right_and_bottom_edges() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world.clone(), three_tabs());
    settle(&mut rt);
    lift(&mut rt, "tab-5");
    rt.pointer_move(1310.0, 850.0);
    settle_held(&mut rt);
    let lifted = rect_of(&rt, "lifted");
    assert!(lifted[0] + lifted[2] <= 1320.0, "lifted card right edge {} must fit inside 1320pt window", lifted[0] + lifted[2]);
    assert!(lifted[1] + lifted[3] <= 860.0, "lifted card bottom edge {} must fit inside 860pt window", lifted[1] + lifted[3]);
    rt.pointer_up(1310.0, 850.0);
    settle(&mut rt);
}

/// Mid-drag interruptions (closing the dragged tab, opening the bar, hiding the sidebar) clear
/// drag state and restore `PagesIgnoreMouse(false)`; switching to Private while holding a normal
/// tab previews and drops nothing there.
#[test]
fn mid_drag_interruptions_clean_up_drag_and_mouse_ignore() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(started(5, THIRD), world, three_tabs());
    settle(&mut rt);

    // 1. Opening the command bar mid-drag cancels the drag and restores mouse events.
    lift(&mut rt, "tab-4");
    assert!(rt.state.drag.is_some());
    key(&mut rt, Key::Command('t'), true);
    settle(&mut rt);
    assert!(rt.state.drag.is_none(), "opening bar cancels drag");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
        "opening bar restores page mouse events"
    );
    rt.pointer_up(100.0, 100.0);
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);

    // 2. Hiding the sidebar mid-drag cancels the drag and restores mouse events.
    lift(&mut rt, "tab-4");
    key(&mut rt, Key::Command('s'), true);
    settle(&mut rt);
    assert!(rt.state.drag.is_none(), "hiding sidebar cancels drag");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
    rt.pointer_up(100.0, 100.0);
    key(&mut rt, Key::Command('s'), true);
    settle(&mut rt);

    // 3. Closing the dragged tab from Chromium mid-drag cancels the drag cleanly.
    lift(&mut rt, "tab-4");
    replay.borrow_mut().deliver(Event::Closed(4));
    settle(&mut rt);
    assert!(rt.state.drag.is_none(), "closing dragged tab cancels drag");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
    rt.pointer_up(100.0, 100.0);
    settle(&mut rt);

    // 4. Switching to Private while holding a normal tab draws no insert line and drops nothing.
    lift(&mut rt, "tab-3");
    private_key(&mut rt);
    assert!(rt.state.b.in_private());
    let target = at(&rt, "tab-list", 0.5, 0.3);
    rt.pointer_move(target.0, target.1);
    settle_held(&mut rt);
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "normal tab shows no drop slot in private space");
    rt.pointer_up(target.0, target.1);
    settle(&mut rt);
    assert!(rt.state.b.current().tabs.is_empty(), "normal tab never drops into private space");
}

/// Dropping a dragged tab over the split-controls strip is a safe no-op (never falls through to
/// `drag::fallback` and silently reorders), and dragging inside Private browsing never shows
/// normal spaces as drop chips.
#[test]
fn non_drop_strips_are_nowhere_and_private_hides_normal_space_chips() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world, |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);
    let before = rt.state.b.current().tabs.clone();
    lift(&mut rt, "tab-6");
    // Hover over a real slot first so `d.last` is populated, then move onto split-controls and drop.
    let real = at(&rt, "tab-5", 0.5, 0.2);
    rt.pointer_move(real.0, real.1);
    settle_held(&mut rt);
    assert!(rt.state.drag.unwrap().last.is_some());
    let ctrl = at(&rt, lointain::split::CONTROLS, 0.5, 0.5);
    drop_at(&mut rt, ctrl);
    assert_eq!(rt.state.b.current().tabs, before, "dropping on split controls never silently reorders");

    // In Private browsing, dragging a private tab must not show normal spaces (Personal, Work) as drop chips.
    private_key(&mut rt);
    open_from_bar(&mut rt, HOME);
    open_from_bar(&mut rt, NEXT);
    let priv_tab = rt.state.b.current().tabs[0];
    lift(&mut rt, &format!("tab-{}", priv_tab.0));
    settle_held(&mut rt);
    let space_texts = texts_in(&rt, "spaces");
    assert!(!space_texts.iter().any(|t| t == "Personal" || t == "Work"), "private drag hides normal space chips: {space_texts:?}");
    rt.pointer_up(100.0, 100.0);
    settle(&mut rt);
}

/// Cancelling a drag by hiding the sidebar (`⌘S`) prevents the page card from previewing or
/// creating a split when the pointer later moves over the page and releases.
#[test]
fn cancelling_drag_with_sidebar_hide_never_splits_page_on_release() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world.clone(), three_tabs());
    settle(&mut rt);
    let card = rt.state.slot.unwrap();
    lift(&mut rt, "tab-4");
    key(&mut rt, Key::Command('s'), true);
    settle(&mut rt);
    assert!(rt.state.drag.is_none());
    let (px, py) = (card[0] + card[2] * 0.8, card[1] + card[3] / 2.0);
    rt.pointer_move(px, py);
    settle_held(&mut rt);
    assert!(rt.state.drop_preview.is_none(), "cancelled drag must not preview a split on the page card");
    rt.pointer_up(px, py);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_none(), "cancelled drag must not split the page on release");
}

/// Scrolling a long tab list with the wheel while holding a tab updates `drag.over` (and the
/// insert line) in lockstep with the scrolled rows so preview always matches drop.
#[test]
fn scrolling_list_while_holding_a_tab_updates_preview_to_match_drop() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(42, HOME), world, |s| {
        let urls: Vec<&str> = (0..40).map(|_| HOME).collect();
        session(&urls)(s);
    });
    settle(&mut rt);
    // Scroll down to the bottom of the 40-tab list and lift the last tab.
    let list_mid = at(&rt, "tab-list", 0.5, 0.5);
    for _ in 0..10 {
        rt.pointer_move(list_mid.0, list_mid.1);
        rt.wheel(list_mid.0, list_mid.1, -120.0);
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    let last = *rt.state.b.current().tabs.last().unwrap();
    lift(&mut rt, &format!("tab-{}", last.0));
    let hold_at = at(&rt, "tab-list", 0.5, 0.45);
    rt.pointer_move(hold_at.0, hold_at.1);
    settle_held(&mut rt);
    let before_spot = rt.state.drag.unwrap().over;
    // Wheel-scroll upward by 60pt without moving the pointer.
    rt.wheel(hold_at.0, hold_at.1, 60.0);
    settle_held(&mut rt);
    let after_spot = rt.state.drag.unwrap().over;
    assert_ne!(after_spot, before_spot, "scrolling while holding a tab must update the previewed gap");
    let expected_gap = match after_spot {
        Some(lointain::drag::Spot::Gap { pinned: false, gap }) => gap,
        other => panic!("expected a list gap after scroll, got {other:?}"),
    };
    let expected_idx = lointain::drag::place_index(&rt.state.b.current().tabs, last, expected_gap, false).unwrap();
    rt.pointer_up(hold_at.0, hold_at.1);
    settle(&mut rt);
    let actual_idx = rt.state.b.current().tabs.iter().position(|t| *t == last).unwrap();
    assert_eq!(actual_idx, expected_idx, "dropped tab must land at the exact gap shown after scrolling");
}

/// Pressing Escape while dragging the split divider restores the original split share and
/// re-enables page mouse events.
#[test]
fn escape_while_dragging_divider_restores_original_share() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(
        vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::SetColorScheme(None)),
            Step::Sent(Command::CreateTab { tab: 4, url: format!("http://{NEXT}") }),
            Step::Sent(Command::CreateTab { tab: 3, url: format!("http://{HOME}") }),
        ],
        world,
        |s| {
            two_restored(s);
            s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
        },
    );
    settle(&mut rt);
    let orig = rt.state.b.active_split().unwrap().share;
    let div = at(&rt, lointain::split::DIVIDER, 0.5, 0.5);
    rt.pointer_move(div.0, div.1);
    rt.pointer_down(div.0, div.1);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(div.0 - 180.0, div.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.divider_held);
    assert_ne!(rt.state.b.active_split().unwrap().share, orig, "divider moved the split");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    assert!(!rt.state.divider_held, "Escape ends divider drag");
    assert_eq!(rt.state.b.active_split().unwrap().share, orig, "Escape restores original share");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
}

/// Switching spaces or ending a split while the split divider is held clears `divider_held` and
/// restores `PagesIgnoreMouse(false)`.
#[test]
fn divider_held_during_space_switch_or_end_split_restores_mouse_ignore() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(
        vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::SetColorScheme(None)),
            Step::Sent(Command::CreateTab { tab: 4, url: format!("http://{NEXT}") }),
            Step::Sent(Command::CreateTab { tab: 3, url: format!("http://{HOME}") }),
        ],
        world,
        |s| {
            two_restored(s);
            s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
        },
    );
    settle(&mut rt);

    // 1. Switch space while holding divider.
    let div = at(&rt, lointain::split::DIVIDER, 0.5, 0.5);
    rt.pointer_move(div.0, div.1);
    rt.pointer_down(div.0, div.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.divider_held);
    shortcut(&mut rt, &replay, "space.next");
    assert!(!rt.state.divider_held, "space switch clears divider_held");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
    rt.pointer_up(div.0, div.1);
    shortcut(&mut rt, &replay, "space.prev");
    settle(&mut rt);

    // 2. End split while holding divider.
    let div = at(&rt, lointain::split::DIVIDER, 0.5, 0.5);
    rt.pointer_move(div.0, div.1);
    rt.pointer_down(div.0, div.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.divider_held);
    shortcut(&mut rt, &replay, "split.end");
    assert!(!rt.state.divider_held, "end_split clears divider_held");
    assert_eq!(
        replay.borrow().host.iter().rev().find(|h| matches!(h, Host::PagesIgnoreMouse(_))),
        Some(&Host::PagesIgnoreMouse(false)),
    );
    rt.pointer_up(div.0, div.1);
    settle(&mut rt);
}

/// Nudging a tab up one row to open a slot and then moving slightly back down while still inside
/// the open slot's drawn rect keeps the slot open (no premature snap-back hiding the neighbour).
#[test]
fn nudging_tab_up_one_row_and_back_keeps_open_slot() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world.clone(), three_tabs());
    settle(&mut rt);
    // Lift the last tab (tab-5) and drag up into tab-4's top half to open slot at index 1.
    let row4 = rect_of(&rt, "tab-4");
    lift(&mut rt, "tab-5");
    let up_y = row4[1] + 6.0;
    rt.pointer_move(120.0, up_y);
    settle_held(&mut rt);
    let slot = rect_of(&rt, "slot");
    assert_eq!(rt.state.drag.unwrap().over, Some(lointain::drag::Spot::Gap { pinned: false, gap: 1 }));
    // Now nudge back down 10pt — still inside the open slot's drawn rect: slot MUST stay open.
    let back_y = (up_y + 10.0).min(slot[1] + slot[3] - 4.0);
    rt.pointer_move(120.0, back_y);
    settle_held(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("slot") && !e.exiting), "slot must stay open while pointer is inside its drawn rect");
    assert_eq!(rt.state.drag.unwrap().over, Some(lointain::drag::Spot::Gap { pinned: false, gap: 1 }));
    let moved_row4 = rect_of(&rt, "tab-4");
    assert!(moved_row4[1] >= slot[1] + slot[3] - 1.0, "neighbour row stays cleanly below the open slot");
    rt.pointer_up(120.0, back_y);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(5), TabId(4)]);
}

/// Dragging a tab down, up, or up over a split row in 3pt steps always opens the slot the instant
/// the hand enters a neighbour: the lifted card never hides a neighbouring row's title, the card
/// matches the slot's width, and opening a slot at row 0 leaves no extra top-padding gap.
#[test]
fn dragging_in_small_steps_never_hides_a_neighbour_row() {
    let check_step = |rt: &Runtime<State>, y: f32, dragged_key: &str, neighbour_keys: &[&str], label: &str| {
        let card = rect_of(rt, "lifted");
        let card_top = card[1];
        let card_bot = card[1] + card[3];
        assert_eq!(card[2], lointain::view::LIFTED_SIZE, "{label} y={y}: floating favicon width must be 30pt");
        assert_eq!(card[3], lointain::view::LIFTED_SIZE, "{label} y={y}: floating favicon height must be 30pt");
        assert!(texts_in(rt, "lifted").is_empty(), "{label} y={y}: floating favicon must have no visible overlay text");
        if let Some(slot_el) = rt.elements().iter().find(|e| e.key.as_deref() == Some("slot") && !e.exiting) {
            let slot = slot_el.rect;
            assert!(
                card[0] >= slot[0] + 6.5,
                "{label} y={y}: floating favicon left {} must clear the 6pt leading dot at {}",
                card[0],
                slot[0]
            );
            let row_slot = rect_of(rt, "row-slot");
            assert!(
                y >= row_slot[1] - 1.0 && y <= row_slot[1] + row_slot[3] + 1.0,
                "{label} y={y}: pointer must stay inside open row-slot {row_slot:?}"
            );
        }
        for &nk in neighbour_keys {
            assert_ne!(nk, dragged_key);
            let r = rect_of(rt, nk);
            let mid = r[1] + r[3] / 2.0;
            assert!(
                mid < card_top || mid > card_bot,
                "{label} y={y}: lifted card [{card_top:.1}..{card_bot:.1}] covers {nk}'s midpoint {mid:.1} (rect {r:?})"
            );
        }
    };

    // 1. Drag DOWN in 3pt steps across 3 tabs.
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world.clone(), three_tabs());
    settle(&mut rt);
    let r3 = rect_of(&rt, "tab-3");
    let r5 = rect_of(&rt, "tab-5");
    lift(&mut rt, "tab-3");
    let mut y = r3[1] + r3[3] / 2.0;
    let end_y = r5[1] + r5[3] / 2.0;
    while y <= end_y {
        rt.pointer_move(120.0, y);
        settle_held(&mut rt);
        check_step(&rt, y, "tab-3", &["tab-4", "tab-5"], "drag-down");
        y += 3.0;
    }
    rt.pointer_up(120.0, end_y);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(4), TabId(5), TabId(3)]);

    // 2. Drag UP in 3pt steps across 3 tabs (including top slot padding check).
    let r4 = rect_of(&rt, "tab-4");
    let r3_now = rect_of(&rt, "tab-3");
    lift(&mut rt, "tab-3");
    let mut y = r3_now[1] + r3_now[3] / 2.0;
    let top_y = r4[1] + r4[3] / 2.0;
    while y >= top_y {
        rt.pointer_move(120.0, y);
        settle_held(&mut rt);
        check_step(&rt, y, "tab-3", &["tab-4", "tab-5"], "drag-up");
        y -= 3.0;
    }
    // At visual index 0, the gap between `slot` bottom and `tab-4` top is normal 2pt (not 7pt).
    let slot_top = rect_of(&rt, "slot");
    let moved_r4 = rect_of(&rt, "tab-4");
    let gap = moved_r4[1] - (slot_top[1] + slot_top[3]);
    assert!(gap <= 3.0, "slot at index 0 must not leave an extra 5pt gap before row 1 (got {gap:.1})");
    rt.pointer_up(120.0, top_y);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4), TabId(5)]);

    // 3. Drag UP over a split row in 3pt steps.
    let (mut rt, _replay) = app_with(started(6, THIRD), world.clone(), |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
        s.b.select_tab(TabId(6)).unwrap();
    });
    settle(&mut rt);
    let r_split = rect_of(&rt, "split-3-4");
    let r6 = rect_of(&rt, "tab-6");
    lift(&mut rt, "tab-6");
    let mut y = r6[1] + r6[3] / 2.0;
    let top_y = r_split[1] + r_split[3] / 2.0;
    while y >= top_y {
        rt.pointer_move(120.0, y);
        settle_held(&mut rt);
        check_step(&rt, y, "tab-6", &["split-3-4", "tab-5"], "drag-up-split");
        y -= 3.0;
    }
    rt.pointer_up(120.0, top_y);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(6), TabId(3), TabId(4), TabId(5)]);

    // 4. Dragging the right-hand tab of a split row down into today's list keeps the lifted card
    // aligned with the sidebar slot (never jumping sideways over the page).
    let (mut rt, _replay) = app_with(started(6, THIRD), world.clone(), |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
        s.b.select_tab(TabId(4)).unwrap();
    });
    settle(&mut rt);
    let sidebar_w = rt.state.theme.layout.sidebar_width;
    let right_half = rect_of(&rt, "tab-4");
    let target_row = rect_of(&rt, "tab-6");
    let (x0, y0) = (right_half[0] + right_half[2] / 2.0, right_half[1] + right_half[3] / 2.0);
    let y1 = target_row[1] + target_row[3] + 10.0;
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        rt.pointer_move(x0, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    let slot = rect_of(&rt, "slot");
    assert_eq!((card[2], card[3]), (lointain::view::LIFTED_SIZE, lointain::view::LIFTED_SIZE));
    assert!(
        card[0] + card[2] <= sidebar_w,
        "dragging right split half into today's list must not overhang page (card={card:?}, sidebar_w={sidebar_w})"
    );
    assert!(
        card[0] >= slot[0] + 6.5,
        "floating favicon from right split half must clear the 6pt leading dot (card={card:?}, slot={slot:?})"
    );
    rt.pointer_up(x0, y1);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_none(), "dropping right split half in today's list unsplits it");

    // 5. Mixed pin pair (pinned tab split with an unpinned today-list tab):
    //    (a) Pulling the pinned half into today's list between two visible rows lands it at the
    //        exact slot shown (ahead of its newly unhidden partner).
    //    (b) Pulling the unpinned half out of the mixed pin pair aligns the lifted card flush with
    //        `row_slot` at x=10 with zero overhang over the page.
    let (mut rt, _replay) = app_with(started(6, THIRD), world.clone(), |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        // tabs = [3, 4, 5, 6]; pin 6 and split (4, 6) so 4 is hidden from today's list (visible: 3, 5).
        s.b.pin(TabId(6)).unwrap();
        s.b.split(TabId(4), TabId(6), lointain_core::Side::Right).unwrap();
        s.b.select_tab(TabId(4)).unwrap();
    });
    settle(&mut rt);
    let pin6 = rect_of(&rt, "pin-6");
    let row5 = rect_of(&rt, "tab-5");
    let (x0, y0) = (pin6[0] + pin6[2] / 2.0, pin6[1] + pin6[3] / 2.0);
    let (x1, y1) = (row5[0] + 60.0, row5[1] + 6.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    let slot = rect_of(&rt, "slot");
    assert_eq!((card[2], card[3]), (lointain::view::LIFTED_SIZE, lointain::view::LIFTED_SIZE));
    assert!(card[0] >= slot[0] + 6.5 && card[0] + card[2] <= rt.state.theme.layout.sidebar_width, "pinned half favicon sits inside slot clearing leading dot (card={card:?}, slot={slot:?})");
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_none(), "dragging pinned half into today's list unsplits");
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(6), TabId(4), TabId(5)], "pinned half lands at the exact slot shown (index 1, right after tab-3)");

    // (b) Now test pulling the unpinned half (tab-4) out of the mixed pin pair.
    let (mut rt, _replay) = app_with(started(6, THIRD), world, |s| {
        session(&[HOME, NEXT, THIRD, HOME])(s);
        s.b.pin(TabId(6)).unwrap();
        s.b.split(TabId(4), TabId(6), lointain_core::Side::Right).unwrap();
        s.b.select_tab(TabId(4)).unwrap();
    });
    settle(&mut rt);
    let sidebar_w = rt.state.theme.layout.sidebar_width;
    let pin4 = rect_of(&rt, "pin-4");
    let row5 = rect_of(&rt, "tab-5");
    let (x0, y0) = (pin4[0] + pin4[2] / 2.0, pin4[1] + pin4[3] / 2.0);
    let (x1, y1) = (row5[0] + 60.0, row5[1] + 6.0);
    rt.pointer_move(x0, y0);
    rt.pointer_down(x0, y0);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        rt.pointer_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        rt.frame(1.0 / 60.0);
    }
    settle_held(&mut rt);
    let card = rect_of(&rt, "lifted");
    let slot = rect_of(&rt, "slot");
    assert_eq!((card[2], card[3]), (lointain::view::LIFTED_SIZE, lointain::view::LIFTED_SIZE));
    assert!(
        card[0] + card[2] <= sidebar_w,
        "dragging unpinned half of mixed pin pair must not overhang page (card={card:?}, sidebar_w={sidebar_w})"
    );
    assert!(
        card[0] >= slot[0] + 6.5,
        "floating favicon from unpinned half of mixed pin pair must clear leading dot (card={card:?}, slot={slot:?})"
    );
    rt.pointer_up(x1, y1);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_none(), "dragging unpinned half into today's list unsplits");
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4), TabId(5)], "unpinned half lands cleanly between tab-3 and tab-5");
}

/// Settings opens as a real tab (`lointain://settings`) via ⌘,, the sidebar gear button, and the
/// command bar; never creates a Chromium page; closes cleanly with ⌘W or Close without touching
/// other tabs; and hides/restores Chromium pages (including splits).
#[test]
fn settings_opens_hides_and_restores_pages_every_way() {
    use Command as C;
    use lointain_engine::seam::Host;

    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: 4, url: format!("http://{NEXT}") }),
        Step::Sent(C::CreateTab { tab: 3, url: format!("http://{HOME}") }),
        // 1. ⌘, opens Settings tab -> ClosePopover + FocusUi (no CreateTab!)
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusUi),
        // 2. ⌘W closes Settings tab -> FocusPage(4) (no CloseTab for internal tab!)
        Step::Sent(C::FocusPage(4)),
        // 3. Gear button opens Settings tab -> ClosePopover + FocusUi
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusUi),
        // 4. Clicking tab-3 switches to tab-3 (Settings tab stays open in sidebar!) -> FocusPage(3)
        Step::Sent(C::FocusPage(3)),
        // 5. Command bar "settings" switches back to existing Settings tab (no duplicate!):
        //    open_bar (ClosePopover), close_bar (FocusPage(3)), select existing Settings tab (FocusUi)
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusPage(3)),
        Step::Sent(C::FocusUi),
        // 6. ⌘W closes Settings tab -> FocusPage(4)
        Step::Sent(C::FocusPage(4)),
    ];
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, replay) = app_with(steps, world, |s| {
        two_restored(s);
        s.b.split(TabId(3), TabId(4), lointain_core::Side::Right).unwrap();
    });
    settle(&mut rt);

    // Before Settings opens, both split pages are shown and there are 2 tabs.
    assert_eq!(rt.state.b.current().tabs.len(), 2);
    assert!(matches!(rt.state.shown, Some((Some(TabId(4)), _, Some((TabId(3), _))))));

    // 1. Open Settings tab with ⌘,
    key(&mut rt, Key::Command(','), true);
    settle(&mut rt);
    assert!(rt.state.settings_active());
    assert_eq!(rt.state.b.current().tabs.len(), 3, "Settings is a real tab in the sidebar");
    assert_eq!(rt.state.b.active_tab().unwrap().url, lointain_core::url::SETTINGS_URL);
    assert!(matches!(rt.state.shown, Some((None, _, None))), "Chromium pages hidden while Settings tab is active");
    assert!(matches!(replay.borrow().host.last(), Some(Host::Show(None, _, None))));

    // 2. Close Settings tab with ⌘W -> only Settings tab closes; split web tabs stay intact!
    key(&mut rt, Key::Command('w'), true);
    settle(&mut rt);
    assert!(!rt.state.settings_active());
    assert_eq!(rt.state.b.current().tabs.len(), 2, "⌘W closed Settings tab, leaving both web tabs intact");
    assert!(matches!(rt.state.shown, Some((Some(TabId(4)), _, Some((TabId(3), _))))), "split pages restored");

    // 3. Open Settings tab with sidebar gear button
    rt.click("settings-button");
    settle(&mut rt);
    assert!(rt.state.settings_active());
    assert_eq!(rt.state.b.current().tabs.len(), 3);

    // 4. Clicking tab-3 switches away while keeping Settings tab in the sidebar
    rt.click("tab-3");
    settle(&mut rt);
    assert!(!rt.state.settings_active());
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));
    assert_eq!(rt.state.b.current().tabs.len(), 3, "Settings tab stays open in sidebar");

    // 5. Command bar "settings" focuses the existing Settings tab without creating a duplicate
    key(&mut rt, Key::Command('t'), true);
    for c in "settings".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.settings_active());
    assert_eq!(rt.state.b.current().tabs.len(), 3, "no duplicate Settings tab created");

    // 6. ⌘W closes the Settings tab
    key(&mut rt, Key::Command('w'), true);
    settle(&mut rt);
    assert!(!rt.state.settings_active());
    assert_eq!(rt.state.b.current().tabs.len(), 2);
    played_to_the_end(&replay, "settings-open-close");
}

/// Interactive Settings controls apply immediately to State, engine commands/host calls, and
/// config.toml / keys.toml on disk.
#[test]
fn settings_controls_apply_live_and_persist() {
    use Command as C;
    use lointain_engine::seam::Host;

    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(C::SetColorScheme(None)),
        // ⌘, opens Settings tab
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusUi),
        // Page colour scheme -> Dark
        Step::Sent(C::SetColorScheme(Some(true))),
        // Sidebar popup -> Left calls apply_config(), which re-applies the active scheme
        Step::Sent(C::SetColorScheme(Some(true))),
    ];
    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        std::fs::create_dir_all(&s.dir).unwrap();
        std::fs::write(s.dir.join("config.toml"), lointain_core::config::DEFAULT_FILE).unwrap();
        std::fs::write(s.dir.join("keys.toml"), lointain_core::keys::DEFAULT_FILE).unwrap();
    });
    settle(&mut rt);

    // Open Settings tab via ⌘,
    key(&mut rt, Key::Command(','), true);
    settle(&mut rt);
    assert!(rt.state.settings_active());

    // Change page colour scheme to Dark -> sends SetColorScheme(Some(true))
    rt.click("settings-scheme-dark");
    settle(&mut rt);
    assert_eq!(rt.state.config.pages.scheme, "dark");

    // Switch to General & Search -> pick Kagi preset
    rt.click("settings-nav-general");
    settle(&mut rt);
    rt.click("settings-preset-kagi");
    settle(&mut rt);
    assert_eq!(rt.state.config.search.name, "Kagi");
    assert_eq!(rt.state.config.search.url, "https://kagi.com/search?q={}");

    // Switch to Extensions -> change popup placement to Left -> reaches Host::PopoverLeft(true)
    rt.click("settings-nav-extensions");
    settle(&mut rt);
    rt.click("settings-popup-side-left");
    settle(&mut rt);
    assert_eq!(rt.state.config.sidebar.popup, "left");
    assert!(replay.borrow().host.contains(&Host::PopoverLeft(true)));

    // Switch to Shortcuts -> record ⌘B for bar.edit (in the top Tabs & Command bar group), then reset back to ⌘L
    rt.click("settings-nav-shortcuts");
    settle(&mut rt);
    rt.click("settings-key-record-bar.edit");
    settle(&mut rt);
    key(&mut rt, Key::Command('b'), true);
    settle(&mut rt);
    assert_eq!(rt.state.keymap.hint("bar.edit"), "⌘B");
    assert!(replay.borrow().host.iter().any(|h| matches!(h, Host::PageKeys(_))));
    rt.click("settings-key-reset-bar.edit");
    settle(&mut rt);
    assert_eq!(rt.state.keymap.hint("bar.edit"), "⌘L");

    // Verify config.toml on disk still has its comments and the new values.
    let saved = std::fs::read_to_string(rt.state.dir.join("config.toml")).unwrap();
    assert!(saved.starts_with("# Lointain settings."));
    let cfg = lointain_core::config::Config::parse(&saved).unwrap();
    assert_eq!(cfg.pages.scheme, "dark");
    assert_eq!(cfg.search.name, "Kagi");
    assert_eq!(cfg.sidebar.popup, "left");

    played_to_the_end(&replay, "settings-controls");
}

/// Completed and failed action toasts: CopyUrl shows a transient success pill, a failed download
/// shows a persistent error pill with Retry (retrying in the active tab without leaking private
/// URLs), virtual-clock expiry restores a held error, Escape dismisses errors, reload clears only
/// config errors, and page scheme preferences leave browser feedback in Air.
#[test]
fn toast_completed_failed_and_system_scheme_flows() {
    let dl_url = "https://example.com/report.pdf";
    let more = [
        Command::StartDownload { tab: TAB, url: dl_url.into() },
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});

    // 1. Air stays light even when pages request dark mode or follow a dark system.
    rt.state.config.pages.scheme = "light".into();
    assert!(!lointain::toast::is_dark(&rt.state));
    rt.state.config.pages.scheme = "dark".into();
    assert!(!lointain::toast::is_dark(&rt.state));
    rt.state.config.pages.scheme = "system".into();
    replay.borrow_mut().world.system_dark = false;
    assert!(!lointain::toast::is_dark(&rt.state));
    replay.borrow_mut().world.system_dark = true;
    assert!(!lointain::toast::is_dark(&rt.state));

    // 2. CopyUrl shows a non-persistent Success toast.
    rt.update(|s, tx| s.run(lointain_core::commands::Action::CopyUrl, tx));
    settle(&mut rt);
    assert_eq!(rt.state.toast.active().map(|t| t.kind), Some(lointain_core::toast::ToastKind::Success));
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Link copied"));

    // 3. Download failure shows a persistent Error toast with Retry button.
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 9,
        name: "report.pdf".into(),
        path: "/tmp/report.pdf".into(),
        received: 100,
        total: 1000,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: dl_url.into(),
        private: false,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.is_persistent() && t.message.contains("report.pdf")));
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Retry"));

    // 4. A transient CopyUrl holds the error and restores it automatically via virtual clock expiry (>4s).
    rt.update(|s, tx| s.run(lointain_core::commands::Action::CopyUrl, tx));
    settle(&mut rt);
    assert_eq!(rt.state.toast.active().map(|t| t.kind), Some(lointain_core::toast::ToastKind::Success));
    assert!(rt.state.toast.held_error().is_some_and(|e| e.message.contains("report.pdf")));
    for _ in 0..50 {
        rt.frame(0.1);
    }
    assert_eq!(rt.state.toast.active().map(|t| t.kind), Some(lointain_core::toast::ToastKind::Error), "held error must return after 4s expiry");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("report.pdf")));

    // 4b. Persistent error must NOT auto-dismiss even after 10s of virtual clock frames.
    for _ in 0..100 {
        rt.frame(0.1);
    }
    assert_eq!(rt.state.toast.active().map(|t| t.kind), Some(lointain_core::toast::ToastKind::Error), "persistent error must stay after 10s");

    // 5. Clicking Retry sends StartDownload without navigating or replacing the active page, and
    //    shows "Retrying report.pdf…" while keeping the failed download row until succeeded.
    click_label(&mut rt, "Retry download");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("Retrying report.pdf")));
    assert!(rt.state.toast.held_error().is_none(), "old download error cleared once retry starts");
    assert!(rt.state.downloads.iter().any(|d| d.id == 9), "failed download row stays until retry succeeds");

    // 5b. When a new download of the same URL succeeds (id 10), stale failed card (id 9) and any
    //     old failed error are cleared, and "Downloaded report.pdf" offers Show in Finder.
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 10,
        name: "report.pdf".into(),
        path: "/tmp/report.pdf".into(),
        received: 100,
        total: 1000,
        speed: 500,
        state: lointain_engine::DownloadState::Going,
        url: dl_url.into(),
        private: false,
    }));
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 10,
        name: "report.pdf".into(),
        path: "/tmp/report.pdf".into(),
        received: 1000,
        total: 1000,
        speed: 0,
        state: lointain_engine::DownloadState::Done,
        url: dl_url.into(),
        private: false,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.message == "Downloaded report.pdf"));
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Show in Finder"));
    assert!(rt.state.downloads.iter().all(|d| d.id != 9), "stale failed download row removed on redownload success");

    // 6. Command-bar Action::DismissToast and Escape both dismiss active toasts.
    rt.update(|s, _| s.warn("Something went wrong"));
    settle(&mut rt);
    rt.update(|s, tx| s.run(lointain_core::commands::Action::DismissToast, tx));
    settle(&mut rt);
    assert!(rt.state.toast.is_empty(), "Action::DismissToast must dismiss active toast");

    rt.update(|s, _| s.warn("Another error"));
    settle(&mut rt);
    key(&mut rt, Key::Escape, false);
    assert!(rt.state.toast.is_empty(), "Escape must dismiss active toast");

    // 7. Undo button disappears when undo state is cleared.
    rt.update(|s, _| {
        s.undo = None;
        s.notify_undo("Moved to Work");
    });
    settle(&mut rt);
    assert!(!texts_in(&rt, "notice").iter().any(|t| t == "Undo"), "dead Undo button must not render when s.undo is None");

    // 8. Long 30-word keychain warning wraps inside the pill and keeps Dismiss button strictly inside pill bounds.
    rt.update(|s, _| s.warn("No page has loaded yet. macOS may be asking for your password for \"Chromium Safe Storage\", maybe on another display: choose Always Allow. If not, the network may just be slow."));
    settle(&mut rt);
    let pill_el = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("notice")).expect("notice pill");
    let dismiss_el = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("toast-dismiss")).expect("dismiss button");
    assert!(pill_el.rect[2] <= lointain::toast::PILL_MAX_W + 1.0, "long pill width {} must stay <= PILL_MAX_W", pill_el.rect[2]);
    assert!(pill_el.rect[3] > 50.0, "long message must wrap onto multiple lines (got h={})", pill_el.rect[3]);
    assert!(
        dismiss_el.rect[0] + dismiss_el.rect[2] <= pill_el.rect[0] + pill_el.rect[2] + 0.5,
        "dismiss button {:?} must sit strictly inside pill {:?}",
        dismiss_el.rect,
        pill_el.rect
    );

    played_to_the_end(&replay, "toast-flows");
}

/// Private browsing leaves no private download errors or URLs behind when it ends.
#[test]
fn toast_private_download_error_never_leaks_after_end_private() {
    let secret = "https://secret.example/private-report.pdf";
    let more = [
        Command::FocusUi,
        Command::EndPrivate,
        Command::FocusPage(TAB),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(rt.state.b.in_private());

    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 42,
        name: "private-report.pdf".into(),
        path: "/tmp/private-report.pdf".into(),
        received: 0,
        total: 500,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: secret.into(),
        private: true,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.private && t.message.contains("private-report.pdf")));

    rt.update(|s, _| s.end_private());
    settle(&mut rt);
    assert!(!rt.state.b.in_private());
    assert!(rt.state.toast.held_error().is_none(), "private error must not be held after end_private");
    assert!(rt.state.downloads.iter().all(|d| d.id != 42), "private download must be dropped on end_private");

    // A late Chromium callback must not repopulate a closed private session.
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 42,
        name: "private-report.pdf".into(),
        path: "/tmp/private-report.pdf".into(),
        received: 500,
        total: 500,
        speed: 0,
        state: lointain_engine::DownloadState::Done,
        url: String::new(),
        private: true,
    }));
    assert!(rt.state.downloads.iter().all(|d| d.id != 42));
    assert!(rt.state.toast.active_for(true).is_none_or(|t| !t.private));

    // Advance past 4s: "Private browsing ended" expires to empty, never restoring the private error.
    for _ in 0..50 {
        rt.frame(0.1);
    }
    assert!(rt.state.toast.is_empty(), "private error must never reappear: {:?}", rt.state.toast.active());
    played_to_the_end(&replay, "toast-private-no-leak");
}

/// Crash recovery targets the specific crashed tab without a duplicate crash toast: clicking
/// Reload sends Reload(TAB), successful Loaded clears recovery, and closing the tab cleans up.
#[test]
fn toast_crash_reload_and_clear_on_load_or_close() {
    let more = [
        Command::Reload(TAB),
        Command::CloseTab(TAB),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});

    // 1. Crash shows native in-pane recovery (no duplicate toast); clicking Reload sends Command::Reload(TAB).
    deliver(&mut rt, &replay, Event::Crashed(TAB));
    assert!(rt.state.toast.is_empty(), "native crash recovery must not show a duplicate crash toast");
    assert!(rt.state.is_recovery_tab(TabId(TAB)));
    click_label(&mut rt, "Reload");
    assert!(rt.state.recovery.get(&TabId(TAB)).is_some_and(|r| r.retrying), "retry stays in Loading… until Chromium confirms");

    // 2. A successful load on the crashed tab clears its recovery state automatically.
    deliver(&mut rt, &replay, Event::Loaded(TAB));
    assert!(!rt.state.is_recovery_tab(TabId(TAB)), "successful load must clear crash recovery");
    assert!(!rt.state.failed.contains(&TabId(TAB)));

    // 3. Closing a crashed tab clears its recovery state cleanly.
    deliver(&mut rt, &replay, Event::Crashed(TAB));
    assert!(rt.state.is_recovery_tab(TabId(TAB)));
    rt.update(|s, _| s.close(lointain_core::TabId(TAB)));
    settle(&mut rt);
    assert!(!rt.state.is_recovery_tab(TabId(TAB)), "closing crashed tab must clear recovery state");
    let notice = rt.state.visible_toast().expect("closing the crashed tab offers Undo");
    assert_eq!(notice.message, "Tab closed");
    assert_eq!(notice.action, Some(lointain_core::toast::ToastAction::Undo));
    played_to_the_end(&replay, "toast-crash-scope");
}

/// Retry from Settings skips the non-CEF Settings tab and dispatches StartDownload on a live
/// Chromium tab; dismissing the failed download card clears its toast so Retry is never dead.
#[test]
fn toast_retry_from_settings_and_after_card_dismiss() {
    let dl_url = "https://example.com/archive.zip";
    let more = [
        Command::ClosePopover,
        Command::FocusUi,
        Command::StartDownload { tab: TAB, url: dl_url.into() },
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});

    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 21,
        name: "archive.zip".into(),
        path: "/tmp/archive.zip".into(),
        received: 0,
        total: 1000,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: dl_url.into(),
        private: false,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("archive.zip")));

    // Switch to native Settings tab (no CEF host), then click Retry: must target live TAB (3), not Settings (4).
    rt.update(|s, _| s.open_settings());
    settle(&mut rt);
    assert!(rt.state.settings_active());
    click_label(&mut rt, "Retry download");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("Retrying archive.zip")));

    // A second failed download dismissed from the sidebar also clears its toast.
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 22,
        name: "other.zip".into(),
        path: "/tmp/other.zip".into(),
        received: 0,
        total: 500,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: "https://example.com/other.zip".into(),
        private: false,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("other.zip")));
    rt.update(|s, _| lointain::downloads::dismiss(s, 22));
    settle(&mut rt);
    assert!(rt.state.toast.is_empty(), "dismissing failed download card must clear its toast");

    // "Clear finished" in the downloads sidebar also clears failed download toasts.
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 23,
        name: "clearme.zip".into(),
        path: "/tmp/clearme.zip".into(),
        received: 0,
        total: 500,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: "https://example.com/clearme.zip".into(),
        private: false,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("clearme.zip")));
    click_label(&mut rt, "Clear finished downloads");
    assert!(rt.state.toast.is_empty(), "Clear finished must clear failed download toasts");

    // A stale RetryDownload toast with no backing download row hides its Retry button and dismisses cleanly if invoked.
    rt.update(|s, _| s.warn_action("Download failed — ghost.zip", lointain_core::toast::ToastAction::RetryDownload(999)));
    settle(&mut rt);
    assert!(!texts_in(&rt, "notice").iter().any(|t| t == "Retry"), "dead Retry button must not render when download row is absent");
    rt.update(|s, tx| s.run_toast_action(&lointain_core::toast::ToastAction::RetryDownload(999), tx));
    settle(&mut rt);
    assert!(rt.state.toast.is_empty(), "invoking dead RetryDownload must dismiss the stale toast");

    played_to_the_end(&replay, "toast-retry-honest");
}

/// Retrying a private download from a Settings tab inside the private space targets the live
/// private tab (never a normal tab), and the default `toast.dismiss` shortcut (`⌃⌘.`) dismisses
/// a persistent error even when a Chromium page holds keyboard focus.
#[test]
fn toast_private_retry_from_settings_and_page_dismiss_chord() {
    let secret = "https://private.example/secret.pdf";
    let more = [
        Command::FocusUi,
        Command::CreatePrivateTab { tab: 5, url: "https://private.example/".into() },
        Command::FocusPage(5),
        Command::ClosePopover,
        Command::FocusUi,
        Command::StartDownload { tab: 5, url: secret.into() },
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});

    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    rt.update(|s, _| s.open_tab("https://private.example/"));
    settle(&mut rt);

    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 51,
        name: "secret.pdf".into(),
        path: "/tmp/secret.pdf".into(),
        received: 0,
        total: 500,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: secret.into(),
        private: true,
    }));
    assert!(rt.state.toast.active().is_some_and(|t| t.private && t.message.contains("secret.pdf")));

    // Open Settings inside private space, then Retry: must target private tab 5, not normal tab 3.
    rt.update(|s, _| s.open_settings());
    settle(&mut rt);
    assert!(rt.state.settings_active());
    click_label(&mut rt, "Retry download");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("Retrying secret.pdf")));

    // Page-side shortcut `toast.dismiss` (`⌃⌘.`) dismisses a persistent error even while Chromium has focus.
    rt.update(|s, _| s.warn("config.toml: line 9 syntax error"));
    settle(&mut rt);
    assert!(rt.state.toast.active().is_some_and(|t| t.is_persistent()));
    deliver(&mut rt, &replay, Event::Shortcut("toast.dismiss".into()));
    assert!(rt.state.toast.is_empty(), "page-side toast.dismiss shortcut must dismiss persistent error");

    played_to_the_end(&replay, "toast-private-retry-and-dismiss");
}

/// Private downloads started while viewing a normal space still get tagged private (never outliving
/// `end_private`), private toasts hide while viewing a normal space (no shoulder-surfing or dead
/// Retry), and retrying a normal download while on a live private tab targets the normal tab.
#[test]
fn toast_private_download_isolation_and_active_tab_retry_parity() {
    let secret = "https://private.example/secret.pdf";
    let normal_dl = "https://www.gnu.org/normal.zip";
    let more = [
        Command::FocusUi,
        Command::CreatePrivateTab { tab: 5, url: "https://private.example/".into() },
        Command::FocusPage(5),
        Command::FocusPage(TAB),
        Command::FocusPage(5),
        Command::CloseTab(5),
        Command::EndPrivate,
        Command::FocusPage(TAB),
        Command::FocusUi,
        Command::EndPrivate,
        Command::FocusPage(TAB),
        Command::FocusUi,
        Command::CreatePrivateTab { tab: 8, url: "https://private.example/".into() },
        Command::FocusPage(8),
        Command::StartDownload { tab: TAB, url: normal_dl.into() },
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});

    // 1. Open private space + private page (tab 5), then switch back to Personal (tab 3).
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    rt.update(|s, _| s.open_tab("https://private.example/"));
    settle(&mut rt);
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(!rt.state.b.in_private());

    // 2. Private page's download fails while Personal space is on screen (Chromium sets `private: true`):
    //    tagged private, hidden in Personal (both toast and sidebar card), and `⌃⌘.` in Personal must not destroy it.
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 77,
        name: "secret.pdf".into(),
        path: "/tmp/secret.pdf".into(),
        received: 0,
        total: 500,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: secret.into(),
        private: true,
    }));
    assert!(rt.state.downloads.iter().any(|d| d.id == 77 && d.private), "private download must honor Chromium's d.private flag");
    assert!(texts_in(&rt, "notice").is_empty(), "private toast must stay hidden while viewing a normal space");
    assert!(!texts_in(&rt, "downloads").iter().any(|t| t == "secret.pdf"), "private download card must stay hidden in normal sidebar");
    deliver(&mut rt, &replay, Event::Shortcut("toast.dismiss".into()));
    assert!(rt.state.toast.active_for(true).is_some_and(|t| t.message.contains("secret.pdf")), "ctrl+cmd+. in Personal must not dismiss a hidden private toast");

    // Switching back to Private restores the private toast; a normal download (`private: false`) starting
    // while Private is on screen stays normal, is not hidden/replaced by private toasts, and survives `end_private`.
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("secret.pdf")));
    deliver(&mut rt, &replay, Event::Download(lointain_engine::Download {
        id: 88,
        name: "normal.zip".into(),
        path: "/tmp/normal.zip".into(),
        received: 0,
        total: 1000,
        speed: 0,
        state: lointain_engine::DownloadState::Failed,
        url: normal_dl.into(),
        private: false,
    }));
    assert!(rt.state.downloads.iter().any(|d| d.id == 88 && !d.private), "normal download starting while Private is on screen must stay normal");
    rt.update(|s, _| s.end_private());
    settle(&mut rt);
    assert!(rt.state.downloads.iter().all(|d| d.id != 77), "private download must be purged on end_private");
    assert!(rt.state.downloads.iter().any(|d| d.id == 88 && !d.private), "normal download must survive end_private");
    for _ in 0..60 {
        rt.frame(0.1);
    }
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("normal.zip")), "normal error must return after Private browsing ended expires");

    // 3. Stepping into an empty Private space and right back out (⇧⌘N, ⇧⌘N) must keep the unread
    //    normal error on screen (never clearing the normal lane).
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(rt.state.b.in_private());
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(!rt.state.b.in_private());
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("normal.zip")), "empty private round-trip must preserve unread normal error");

    // 4. Switch to a live private tab (tab 8, NOT Settings), and click Retry on the normal error:
    //    the active-tab privacy filter must skip private tab 8 and send StartDownload to normal TAB (3).
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    rt.update(|s, _| s.open_tab("https://private.example/"));
    settle(&mut rt);
    assert!(rt.state.b.in_private() && !rt.state.settings_active());
    click_label(&mut rt, "Retry download");
    assert!(rt.state.toast.active().is_some_and(|t| t.message.contains("Retrying normal.zip")));

    played_to_the_end(&replay, "toast-private-isolation-and-active-tab-parity");
}

/// Clear finished in a normal space removes only visible finished entries and their normal
/// notifications without touching hidden private entries or private notifications; retry and
/// completion clear stale failures strictly within their own private boundary.
#[test]
fn download_clear_finished_and_retry_completion_respect_private_boundary() {
    let shared_url = "https://example.com/shared.pdf";
    let more = [
        Command::FocusUi,
        Command::CreatePrivateTab { tab: 5, url: "https://private.example/".into() },
        Command::FocusPage(5),
        Command::FocusPage(TAB),
        Command::FocusPage(5),
        Command::StartDownload { tab: 5, url: shared_url.into() },
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});

    // Open private session with one live private tab (tab 5), then return to Personal (tab 3).
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    rt.update(|s, _| s.open_tab("https://private.example/"));
    settle(&mut rt);
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(!rt.state.b.in_private());

    let mk = |id, name: &str, state, url: &str, private| lointain_engine::Download {
        id,
        name: name.into(),
        path: format!("/tmp/{name}"),
        received: if state == lointain_engine::DownloadState::Done { 1000 } else { 200 },
        total: 1000,
        speed: 100,
        state,
        url: url.into(),
        private,
    };

    // Normal downloads: one running (10), one failed on shared_url (11).
    deliver(&mut rt, &replay, Event::Download(mk(10, "normal-running.zip", lointain_engine::DownloadState::Going, "https://example.com/run.zip", false)));
    deliver(&mut rt, &replay, Event::Download(mk(11, "normal-failed.pdf", lointain_engine::DownloadState::Failed, shared_url, false)));
    // Hidden private downloads: one running (20), one failed on the SAME shared_url (21), one done (22).
    deliver(&mut rt, &replay, Event::Download(mk(20, "secret-running.zip", lointain_engine::DownloadState::Going, "https://private.example/run.zip", true)));
    deliver(&mut rt, &replay, Event::Download(mk(21, "secret-failed.pdf", lointain_engine::DownloadState::Failed, shared_url, true)));
    deliver(&mut rt, &replay, Event::Download(mk(22, "secret-done.pdf", lointain_engine::DownloadState::Done, "https://private.example/done.pdf", true)));
    // Re-deliver private failure so private lane holds the unread failure for id 21.
    deliver(&mut rt, &replay, Event::Download(mk(23, "secret-failed-2.pdf", lointain_engine::DownloadState::Failed, shared_url, true)));

    // 1. In normal space, Clear finished removes ONLY normal finished/failed (id 11) and its toast.
    //    Running normal (10) AND all hidden private entries (20, 21, 22, 23) + private failure toast stay intact.
    click_label(&mut rt, "Clear finished downloads");
    assert!(rt.state.downloads.iter().all(|d| d.id != 11), "visible normal failed download cleared");
    assert!(rt.state.downloads.iter().any(|d| d.id == 10 && !d.private), "running normal download kept");
    for pid in [20, 21, 22, 23] {
        assert!(rt.state.downloads.iter().any(|d| d.id == pid && d.private), "hidden private download {pid} must not be lost");
    }
    assert!(rt.state.toast.active_for(false).is_none(), "normal failed toast cleared");
    assert!(
        rt.state.toast.active_for(true).is_some_and(|t| t.private && t.message.contains("secret-failed-2.pdf")),
        "hidden private failure toast must survive Clear finished in normal space"
    );

    // 2. Normal completion for shared_url must NOT clear hidden private failures or private failure toasts.
    deliver(&mut rt, &replay, Event::Download(mk(12, "shared.pdf", lointain_engine::DownloadState::Going, shared_url, false)));
    deliver(&mut rt, &replay, Event::Download(mk(12, "shared.pdf", lointain_engine::DownloadState::Done, shared_url, false)));
    assert!(rt.state.downloads.iter().any(|d| d.id == 21 && d.private), "normal completion must not remove private failure 21");
    assert!(rt.state.downloads.iter().any(|d| d.id == 23 && d.private), "normal completion must not remove private failure 23");
    assert!(
        rt.state.toast.active_for(true).is_some_and(|t| t.private && t.message.contains("secret-failed-2.pdf")),
        "normal completion must not clear private failure toast"
    );

    // 3. Switch to Private, click Retry on the private failure, then complete the private redownload:
    //    clears stale private failures (21, 23) without touching normal completed download (12).
    rt.update(|s, _| s.open_private());
    settle(&mut rt);
    assert!(texts_in(&rt, "notice").iter().any(|t| t.contains("secret-failed-2.pdf")));
    click_label(&mut rt, "Retry download");
    assert!(rt.state.toast.active_for(true).is_some_and(|t| t.private && t.message.contains("Retrying secret-failed-2.pdf")));
    deliver(&mut rt, &replay, Event::Download(mk(24, "shared.pdf", lointain_engine::DownloadState::Going, shared_url, true)));
    deliver(&mut rt, &replay, Event::Download(mk(24, "shared.pdf", lointain_engine::DownloadState::Done, shared_url, true)));
    assert!(rt.state.downloads.iter().all(|d| d.id != 21 && d.id != 23), "private completion clears stale private failures for same URL");
    assert!(rt.state.downloads.iter().any(|d| d.id == 12 && !d.private), "private completion keeps normal downloads intact");
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Show in Finder"), "private completion toast offers Show in Finder");

    played_to_the_end(&replay, "download-clear-and-retry-private-boundary");
}

/// Inline PDF preview against Chromium's recorded answers: open sample.pdf from the command bar,
/// verify sidebar title and zero downloads, find text inside the PDF, zoom, and stop finding.
#[test]
fn pdf_previews_in_tab_with_title_find_and_zoom() {
    use lointain::find::Found;
    let (mut rt, replay) = app(trace("pdf-preview.jsonl"));
    open_from_bar(&mut rt, "http://127.0.0.1:47183/sample.pdf");
    assert!(rt.state.downloads.is_empty(), "inline PDF must preview, not download");
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == "sample.pdf"), "sidebar shows PDF filename even with internal title; got {row:?}");

    key(&mut rt, Key::Command('f'), true);
    for c in "ALPHA".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    settle(&mut rt);
    assert_eq!(rt.state.find.found, Some(Found { count: 1, active: 0 }));
    // Intermediate (0, 0, last=false) update from Chromium PDF viewer must not flash "No matches".
    replay.borrow_mut().deliver(lointain_engine::Event::Found { tab: TAB, count: 0, active: 0, last: false });
    settle(&mut rt);
    assert_eq!(rt.state.find.found, Some(Found { count: 1, active: 0 }));
    let count = texts_in(&rt, "find-count").concat();
    assert_eq!(count, "1 / 1", "find pill shows PDF match count; got {count:?}");
    let pill = texts_in(&rt, "find");
    assert!(!pill.iter().any(|t| t == "No matches"), "find pill must not flash No matches; got {pill:?}");

    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    shortcut(&mut rt, &replay, "page.zoom_in");
    shortcut(&mut rt, &replay, "page.zoom_reset");
    settle(&mut rt);
    played_to_the_end(&replay, "pdf-preview.jsonl");
}

/// Print command reaches a PDF tab.
#[test]
fn pdf_tab_receives_print_command() {
    use lointain_engine::Command as C;
    let mut steps = trace("pdf-preview.jsonl");
    steps.push(Step::Sent(C::Print(TAB)));
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "http://127.0.0.1:47183/sample.pdf");
    key(&mut rt, Key::Command('f'), true);
    for c in "ALPHA".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    settle(&mut rt);
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    shortcut(&mut rt, &replay, "page.zoom_in");
    shortcut(&mut rt, &replay, "page.zoom_reset");
    shortcut(&mut rt, &replay, "page.print");
    settle(&mut rt);
    played_to_the_end(&replay, "pdf-preview-print");
}

/// Clicking a finished PDF download card previews it in a new Lointain tab with a clean decoded
/// filename in the sidebar and address pill; when preview_pdfs is false it does not open a tab.
#[test]
fn clicking_finished_pdf_download_previews_in_tab() {
    use lointain_engine::{Command as C, Download, DownloadState, Event as E};
    let steps = vec![
        Step::Got(E::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: TAB, url: "file:///tmp/Quarterly%20Report.pdf#navpanes=0".into() }),
        Step::Got(E::Loading { tab: TAB, loading: true, back: false, forward: false, secure: false }),
        Step::Got(E::Url(TAB, "file:///tmp/Quarterly%20Report.pdf#navpanes=0".into())),
        Step::Got(E::Loading { tab: TAB, loading: false, back: false, forward: false, secure: false }),
        Step::Got(E::Title(TAB, "Microsoft Word - Q4_Draft.docx".into())),
        Step::Sent(C::FocusPage(TAB)),
        Step::Sent(C::FocusPage(TAB)),
    ];
    let (mut rt, replay) = app(steps);
    settle(&mut rt);
    replay.borrow_mut().deliver(E::Download(Download {
        id: 1,
        name: "Quarterly Report.pdf".into(),
        path: "/tmp/Quarterly Report.pdf".into(),
        received: 4200,
        total: 4200,
        speed: 0,
        state: DownloadState::Done,
        url: "https://example.com/Quarterly%20Report.pdf".into(),
        private: false,
    }));
    settle(&mut rt);
    rt.click("download-1");
    settle(&mut rt);
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == "Quarterly Report.pdf"), "sidebar shows clean decoded PDF filename; got {row:?}");
    let addr = texts_in(&rt, "address");
    assert!(addr.iter().any(|t| t == "Quarterly Report.pdf"), "address pill shows decoded filename; got {addr:?}");
    // Clicking the same finished PDF card again selects the existing tab instead of opening a duplicate.
    let count_after_first = rt.state.b.tabs.len();
    rt.click("download-1");
    settle(&mut rt);
    assert_eq!(rt.state.b.tabs.len(), count_after_first, "second click must reuse existing PDF tab");
    played_to_the_end(&replay, "download-pdf-preview");

    // With preview_pdfs disabled, clicking a PDF download card does NOT open a tab
    // (replay fails on any unexpected CreateTab).
    let (mut rt_off, replay_off) = app_with(
        vec![Step::Got(E::Ready), Step::Sent(C::SetColorScheme(None))],
        World::default(),
        |s| s.config.downloads.preview_pdfs = false,
    );
    settle(&mut rt_off);
    replay_off.borrow_mut().deliver(E::Download(Download {
        id: 2,
        name: "Quarterly Report.pdf".into(),
        path: "/nonexistent-lointain-test/Quarterly Report.pdf".into(),
        received: 4200,
        total: 4200,
        speed: 0,
        state: DownloadState::Done,
        url: "https://example.com/Quarterly%20Report.pdf".into(),
        private: false,
    }));
    settle(&mut rt_off);
    let before = rt_off.state.b.tabs.len();
    rt_off.click("download-2");
    settle(&mut rt_off);
    assert_eq!(rt_off.state.b.tabs.len(), before, "disabled preview_pdfs must not open a tab");
    played_to_the_end(&replay_off, "download-pdf-preview-off");
}

/// With preview_pdfs disabled, pressing Enter on a typed local PDF path in the bar does NOT open
/// a Chromium tab (avoids leaving a blank tab behind).
#[test]
fn typing_local_pdf_path_with_preview_off_does_not_open_tab() {
    use lointain_engine::{Command as C, Event as E};
    let steps = vec![
        Step::Got(E::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusUi),
    ];
    let (mut rt, replay) = app_with(steps, World::default(), |s| s.config.downloads.preview_pdfs = false);
    open_from_bar(&mut rt, "/nonexistent-lointain-test/My Doc.pdf");
    assert!(rt.state.b.tabs.is_empty(), "preview_pdfs=false must not create a tab for local PDFs");
    played_to_the_end(&replay, "local-pdf-path-off");
}

/// Opening a local PDF via macOS OpenUrl (`odoc` / Finder Open With) previews it in a new tab.
#[test]
fn opening_local_pdf_from_another_app_previews_in_tab() {
    use lointain_engine::{Command as C, Event as E};
    let steps = vec![
        Step::Got(E::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: TAB, url: "file:///tmp/From%20Finder.pdf#navpanes=0".into() }),
        Step::Got(E::Url(TAB, "file:///tmp/From%20Finder.pdf#navpanes=0".into())),
        Step::Got(E::Loading { tab: TAB, loading: false, back: false, forward: false, secure: false }),
        Step::Sent(C::FocusPage(TAB)),
        Step::Sent(C::Activate),
    ];
    let (mut rt, replay) = app(steps);
    settle(&mut rt);
    replay.borrow_mut().deliver(E::OpenUrl("file:///tmp/From%20Finder.pdf".into()));
    settle(&mut rt);
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == "From Finder.pdf"), "OpenUrl PDF shows decoded name; got {row:?}");
    played_to_the_end(&replay, "open-url-pdf");
}

/// Typing a local PDF path (with spaces) in the command bar opens it as a percent-encoded file:// tab.
#[test]
fn typing_local_pdf_path_in_bar_opens_file_url_tab() {
    use lointain_engine::{Command as C, Event as E};
    let steps = vec![
        Step::Got(E::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::ClosePopover),
        Step::Sent(C::FocusUi),
        Step::Sent(C::CreateTab { tab: TAB, url: "file:///tmp/My%20Doc.pdf#navpanes=0".into() }),
        Step::Got(E::Url(TAB, "file:///tmp/My%20Doc.pdf#navpanes=0".into())),
        Step::Got(E::Loading { tab: TAB, loading: false, back: false, forward: false, secure: false }),
        Step::Sent(C::FocusPage(TAB)),
    ];
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, "/tmp/My Doc.pdf");
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == "My Doc.pdf"), "local file PDF tab shows decoded filename; got {row:?}");
    assert_eq!(rt.state.b.tab(TabId(TAB)).unwrap().url, "file:///tmp/My%20Doc.pdf", "Tab.url stays clean without #navpanes=0");
    assert!(rt.state.history.iter().all(|h| !h.url.contains("#navpanes=0")), "history never stores #navpanes=0");
    played_to_the_end(&replay, "local-pdf-path");
}

/// Private PDF preview renders inside the private space, keeps the URL out of history, and cleans up on EndPrivate.
#[test]
fn pdf_private_preview_stays_out_of_history() {
    let (mut rt, replay) = app(trace("pdf-private.jsonl"));
    settle(&mut rt);
    private_key(&mut rt);
    assert!(rt.state.b.in_private());
    open_from_bar(&mut rt, "http://127.0.0.1:47183/sample.pdf");
    assert!(rt.state.downloads.is_empty(), "private inline PDF must preview, not download");
    assert!(!rt.state.history.iter().any(|h| h.url.contains("sample.pdf")), "private PDF must not enter history");
    let row = tab_row_texts(&rt, 4);
    assert!(row.iter().any(|t| t == "sample.pdf"), "private sidebar shows PDF filename; got {row:?}");
    shortcut(&mut rt, &replay, "tab.close");
    settle(&mut rt);
    assert!(!rt.state.b.in_private());
    played_to_the_end(&replay, "pdf-private.jsonl");
}

/// An SPA that calls `window.open("about:blank", "_blank")` and then navigates the window to a
/// `blob:` PDF URL is adopted via `STRAY` into a real Lointain tab.
#[test]
fn stray_popup_navigating_to_blob_pdf_opens_in_tab() {
    use lointain_engine::{Command as C, Event as E, STRAY};
    let blob = "blob:https://shop.sbb.ch/1bc82cbd-f0eb-4156-8732-342e91e3d738";
    let steps = vec![
        Step::Got(E::Ready),
        Step::Sent(C::SetColorScheme(None)),
        Step::Sent(C::CreateTab { tab: TAB, url: blob.into() }),
        Step::Got(E::Loading { tab: TAB, loading: true, back: false, forward: false, secure: true }),
        Step::Got(E::Url(TAB, blob.into())),
        Step::Got(E::Loading { tab: TAB, loading: false, back: false, forward: false, secure: true }),
        Step::Got(E::Title(TAB, "Billet CFF.pdf".into())),
    ];
    let (mut rt, replay) = app(steps);
    settle(&mut rt);
    replay.borrow_mut().deliver(E::OpenTab { from: STRAY, url: blob.into(), foreground: true, private: false });
    settle(&mut rt);
    let row = tab_row_texts(&rt, TAB);
    assert!(row.iter().any(|t| t == "Billet CFF.pdf"), "adopted blob PDF tab shows title; got {row:?}");
    let addr = texts_in(&rt, "address");
    assert!(addr.iter().any(|t| t == "shop.sbb.ch"), "address pill shows origin host; got {addr:?}");
    played_to_the_end(&replay, "stray-blob-pdf");
}

/// Focused mode (collapsed sidebar): top-right Find trigger opens Find in page, compact Previous /
/// Next / Close buttons drive Chromium's Find engine (staying disabled when empty or at 0 matches),
/// ⌘G / ⇧⌘G step matches, and closing clears highlights and restores focus to the page.
#[test]
fn collapsed_strip_find_trigger_and_compact_prev_next_close_buttons() {
    let f = |text: &str, forward: bool, next: bool| Command::Find { tab: TAB, text: text.into(), forward, next };
    let more = [
        Command::ClosePopover,
        f("g", true, false),
        f("g", true, true),
        f("g", false, true),
        f("g", true, true),
        f("g", false, true),
        f("", true, false),
        Command::StopFinding(TAB),
        Command::FocusPage(TAB),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    // Collapse the sidebar into Focused Mode.
    rt.update(|s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.presented("collapsed-strip").is_some(), "collapsed strip is visible");
    assert!(rt.presented("strip-find").is_some(), "top-right Find trigger is visible");

    // Click top-right Find trigger to open Find in page (empty state).
    click_label(&mut rt, "Find in page");
    assert!(rt.state.bar.open && rt.state.bar.mode == lointain::state::BarMode::Find);
    assert!(rt.presented("find-count").is_none(), "empty query shows no counter");
    // Disabled Previous / Next buttons must not send Find commands while empty.
    click_label(&mut rt, "Previous match");
    click_label(&mut rt, "Next match");

    // Type a query -> Chromium searches; deliver 0 matches -> disabled prev/next stay silent.
    key(&mut rt, Key::Text("g".into()), false);
    deliver(&mut rt, &replay, Event::Found { tab: TAB, count: 0, active: 0, last: true });
    assert!(texts_in(&rt, "find").iter().any(|t| t == "No matches"));
    click_label(&mut rt, "Previous match");
    click_label(&mut rt, "Next match");

    // Deliver 3 matches -> counter reads "1 / 3" (accessible "1 of 3"); Next and Previous buttons step and preserve input focus.
    deliver(&mut rt, &replay, Event::Found { tab: TAB, count: 3, active: 1, last: true });
    assert_eq!(texts_in(&rt, "find-count").concat(), "1 / 3", "{:?}", texts_in(&rt, "find"));
    click_label(&mut rt, "Next match");
    assert!(rt.elements().iter().any(|e| e.focused && e.path.contains(lointain::bar::INPUT)), "Next keeps input focus");
    click_label(&mut rt, "Previous match");
    assert!(rt.elements().iter().any(|e| e.focused && e.path.contains(lointain::bar::INPUT)), "Previous keeps input focus");

    // Keyboard equivalents: ⌘G (next) and ⇧⌘G (previous).
    rt.key(KeyEvent { key: Key::Command('g'), mods: Mods { cmd: true, ..Default::default() } });
    settle(&mut rt);
    rt.key(KeyEvent { key: Key::Command('g'), mods: Mods { cmd: true, shift: true, ..Default::default() } });
    settle(&mut rt);

    // Clearing the query clears highlights and returns to empty state.
    key(&mut rt, Key::Backspace, false);
    assert!(rt.state.find.searched.is_empty());
    assert!(rt.presented("find-count").is_none(), "cleared query hides counter");

    // Click Close Find button -> stops finding and closes overlay.
    click_label(&mut rt, "Close Find");
    assert!(!rt.state.bar.open, "Close Find button closed Find");
    played_to_the_end(&replay, "collapsed-find-controls");
}

/// Collapsed strip Back and Forward buttons remain wired to Chromium navigation, and toggling Find
/// while open closes it cleanly.
#[test]
fn collapsed_strip_nav_controls_and_find_toggle() {
    let more = [
        Command::Back(TAB),
        Command::Forward(TAB),
        Command::ClosePopover,
        Command::StopFinding(TAB),
        Command::FocusPage(TAB),
    ];
    let (mut rt, replay) = after_open_page(&more, |_| {});
    deliver(&mut rt, &replay, Event::Loading { tab: TAB, loading: false, back: true, forward: true, secure: true });
    rt.update(|s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
    }
    click_label(&mut rt, "Back");
    click_label(&mut rt, "Forward");
    // Open then toggle closed via find::toggle (covers both open and close branches).
    rt.update(|s, tx| lointain::find::toggle(s, tx));
    settle(&mut rt);
    assert!(rt.state.bar.open && rt.state.bar.mode == lointain::state::BarMode::Find);
    rt.update(|s, tx| lointain::find::toggle(s, tx));
    settle(&mut rt);
    assert!(!rt.state.bar.open);
    played_to_the_end(&replay, "collapsed-strip-nav-and-toggle");
}

// ---- horizontal sidebar drag-and-drop invariants ----------------------------------------------

fn assert_rect_eq(actual: [f32; 4], expected: [f32; 4], msg: &str) {
    for i in 0..4 {
        assert!(
            (actual[i] - expected[i]).abs() < 0.05,
            "{msg}: rect {actual:?} drifted from resting {expected:?}"
        );
    }
}

/// Horizontal Space dots keep their exact resting positions throughout drag, hover across two
/// adjacent Spaces (Work and Reading), drop, undo, and Escape cancel — with no expanding chips
/// or visible overlay text, target-only halo & enlarged center dot, centered floating favicon
/// above the target without covering it, and generous hit areas.
#[test]
fn horizontal_space_dots_stay_invariant_and_target_adjacent_spaces_with_undo_and_cancel() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world, |s| {
        three_tabs()(s);
        s.b.new_space("Reading");
        s.b.switch_space(lointain_core::SpaceId(1)).unwrap();
    });
    settle(&mut rt);

    let id1 = rt.state.b.spaces[0].id;
    let id2 = rt.state.b.spaces[1].id;
    let id3 = rt.state.b.spaces[2].id;
    let k1 = format!("space-{}", id1.0);
    let k2 = format!("space-{}", id2.0);
    let k3 = format!("space-{}", id3.0);
    let dk2 = format!("space-dot-{}", id2.0);
    let dk3 = format!("space-dot-{}", id3.0);

    // Record exact resting horizontal coordinates for all three Spaces.
    let rest1 = rect_of(&rt, &k1);
    let rest2 = rect_of(&rt, &k2);
    let rest3 = rect_of(&rt, &k3);
    assert!((rest1[1] - rest2[1]).abs() < 0.05 && (rest2[1] - rest3[1]).abs() < 0.05, "space dots must align horizontally");
    assert!(rest1[0] < rest2[0] && rest2[0] < rest3[0], "space dots stay in horizontal left-to-right order");
    assert_eq!((rest1[2], rest1[3]), (28.0, 28.0));
    assert_eq!((rest2[2], rest2[3]), (28.0, 28.0));
    assert_eq!((rest3[2], rest3[3]), (28.0, 28.0));

    let check_invariant = |rt: &Runtime<State>, stage: &str| {
        assert_rect_eq(rect_of(rt, &k1), rest1, &format!("{stage}: space-1"));
        assert_rect_eq(rect_of(rt, &k2), rest2, &format!("{stage}: space-2"));
        assert_rect_eq(rect_of(rt, &k3), rest3, &format!("{stage}: space-3"));
        assert!(texts_in(rt, "spaces").is_empty(), "{stage}: no visible labels or chips in spaces bar");
    };

    // 1. Start drag: dots do not move, accessible labels update, floating favicon has no visible text.
    lift(&mut rt, "tab-5");
    settle_held(&mut rt);
    check_invariant(&rt, "drag-start");
    assert!(texts_in(&rt, "lifted").is_empty(), "floating favicon has no visible overlay text");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(k2.as_str()) && e.label.as_deref() == Some("Move to Work")));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(k3.as_str()) && e.label.as_deref() == Some("Move to Reading")));

    // 2. Hover Work: only Work is tinted & enlarged, favicon centered cleanly above it.
    let (x2, y2) = (rest2[0] + rest2[2] / 2.0, rest2[1] + rest2[3] / 2.0);
    rt.pointer_move(x2, y2);
    settle_held(&mut rt);
    check_invariant(&rt, "hover-work");
    assert_eq!(rt.state.drag.unwrap().over, Some(lointain::drag::Spot::Space(id2)));
    let fav2 = rect_of(&rt, "lifted");
    assert_eq!((fav2[2], fav2[3]), (lointain::view::LIFTED_SIZE, lointain::view::LIFTED_SIZE));
    let fav2_cx = fav2[0] + fav2[2] / 2.0;
    assert!((fav2_cx - x2).abs() < 1.0, "favicon centered horizontally above Work dot: {fav2:?} vs {rest2:?}");
    assert!(fav2[1] + fav2[3] <= rest2[1] - 4.0, "favicon sits above Work dot without covering it: {fav2:?} vs {rest2:?}");
    let scale2 = rt.presented_pose(&dk2).expect("work center dot").scale();
    let scale3 = rt.presented_pose(&dk3).expect("reading center dot").scale();
    assert!(scale2 > 1.25, "hovered Work center dot must enlarge (scale={scale2})");
    assert!((scale3 - 1.0).abs() < 0.05, "unhovered Reading center dot must stay 1.0 (scale={scale3})");

    // 3. Cross the 4pt gap between Work and Reading (generous hit area) onto Reading.
    let gap_near_reading = (rest3[0] - 1.0, rest3[1] + rest3[3] / 2.0);
    rt.pointer_move(gap_near_reading.0, gap_near_reading.1);
    settle_held(&mut rt);
    assert_eq!(rt.state.drag.unwrap().over, Some(lointain::drag::Spot::Space(id3)), "generous hit area near Reading dot targets Reading");

    let (x3, y3) = (rest3[0] + rest3[2] / 2.0, rest3[1] + rest3[3] / 2.0);
    rt.pointer_move(x3, y3);
    settle_held(&mut rt);
    check_invariant(&rt, "hover-reading");
    assert_eq!(rt.state.drag.unwrap().over, Some(lointain::drag::Spot::Space(id3)));
    let fav3 = rect_of(&rt, "lifted");
    let fav3_cx = fav3[0] + fav3[2] / 2.0;
    assert!((fav3_cx - x3).abs() < 1.0, "favicon centered horizontally above Reading dot: {fav3:?} vs {rest3:?}");
    assert!(fav3[1] + fav3[3] <= rest3[1] - 4.0, "favicon sits above Reading dot without covering it: {fav3:?} vs {rest3:?}");
    assert!(fav3_cx > fav2_cx + 20.0, "favicon moved from Work to Reading");
    let scale2_after = rt.presented_pose(&dk2).expect("work dot").scale();
    let scale3_after = rt.presented_pose(&dk3).expect("reading dot").scale();
    assert!((scale2_after - 1.0).abs() < 0.05, "Work center dot returns to 1.0 (scale={scale2_after})");
    assert!(scale3_after > 1.25, "Reading center dot enlarges (scale={scale3_after})");

    // 4. Drop on Reading -> moves tab, shows Undo toast, dots stay invariant -> click Undo restores tab.
    let before_tabs = rt.state.b.current().tabs.clone();
    drop_at(&mut rt, (x3, y3));
    check_invariant(&rt, "after-drop-reading");
    assert_eq!(rt.state.b.tab(TabId(5)).unwrap().space, id3);
    assert!(texts_in(&rt, "notice").iter().any(|t| t == "Moved to Reading"));
    click_label(&mut rt, "Undo the move");
    settle(&mut rt);
    check_invariant(&rt, "after-undo");
    assert_eq!(rt.state.b.current().tabs, before_tabs);
    assert_eq!(rt.state.b.current().active, Some(TabId(5)));

    // 5. Lift again, hover Work, press Escape -> cancels cleanly and dots stay invariant.
    lift(&mut rt, "tab-5");
    rt.pointer_move(x2, y2);
    settle_held(&mut rt);
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
    check_invariant(&rt, "after-cancel");
    assert!(rt.state.drag.is_none());
    assert_eq!(rt.state.b.current().tabs, before_tabs);
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("lifted") && !e.exiting));
}

/// Thin insertion line (2pt) with 6pt leading dot during reorder, subtle dashed pin slots (both
/// empty and populated) with no visible overlay text, and full reorder + pin + unpin + Escape cancel.
#[test]
fn thin_insertion_line_with_leading_dot_and_subtle_dashed_pin_slots() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world, three_tabs());
    settle(&mut rt);

    // 1. Reorder: verify thin 2pt insertion line + 6pt leading dot + 30×30 favicon with no text.
    let r3 = rect_of(&rt, "tab-3");
    lift(&mut rt, "tab-5");
    rt.pointer_move(r3[0] + 80.0, r3[1] + 8.0);
    settle_held(&mut rt);
    let line = rect_of(&rt, "slot-line");
    let dot = rect_of(&rt, "slot-dot");
    let fav = rect_of(&rt, "lifted");
    assert!((line[3] - 2.0).abs() < 0.1, "insertion line must be thin 2pt: {line:?}");
    assert!((dot[2] - 6.0).abs() < 0.1 && (dot[3] - 6.0).abs() < 0.1, "leading dot must be 6×6: {dot:?}");
    assert!((dot[0] - line[0]).abs() < 0.5, "leading dot sits at left edge of insertion line");
    assert!(texts_in(&rt, "slot").is_empty(), "insertion slot has no visible text");
    assert!(texts_in(&rt, "lifted").is_empty(), "floating favicon has no visible text");
    assert_eq!((fav[2], fav[3]), (lointain::view::LIFTED_SIZE, lointain::view::LIFTED_SIZE));
    assert!(fav[0] >= dot[0] + dot[2], "floating favicon clears leading dot");
    drop_at(&mut rt, (r3[0] + 80.0, r3[1] + 8.0));
    assert_eq!(rt.state.b.current().tabs, vec![TabId(5), TabId(3), TabId(4)]);

    // 2. Empty pin slot: no visible text, retains accessible name, dropping pins the tab.
    lift(&mut rt, "tab-4");
    let pz = rect_of(&rt, "pin-zone");
    assert!(texts_in(&rt, "pin-zone").is_empty(), "empty pin slot has no visible text");
    assert!((pz[3] - 42.0).abs() < 0.5, "empty pin slot matches 42pt pin height: {pz:?}");
    let (px, py) = (pz[0] + pz[2] / 2.0, pz[1] + pz[3] / 2.0);
    rt.pointer_move(px, py);
    settle_held(&mut rt);
    let fav_pin = rect_of(&rt, "lifted");
    assert!((fav_pin[0] + fav_pin[2] / 2.0 - px).abs() < 1.5, "floating favicon centers in empty pin slot");
    drop_at(&mut rt, (px, py));
    assert_eq!(rt.state.b.current().pinned, vec![TabId(4)]);

    // 3. Populated pin slot: drag tab-3 into pins -> dashed 42pt slot, drop pins it -> unpin it back.
    lift(&mut rt, "tab-3");
    let p4 = rect_of(&rt, "pin-4");
    rt.pointer_move(p4[0] + p4[2] * 0.2, p4[1] + p4[3] / 2.0);
    settle_held(&mut rt);
    let pslot = rect_of(&rt, "slot");
    assert!((pslot[3] - 42.0).abs() < 0.5, "pin slot height is 42pt");
    assert!(texts_in(&rt, "slot").is_empty(), "pin slot has no visible text");
    drop_at(&mut rt, (p4[0] + p4[2] * 0.2, p4[1] + p4[3] / 2.0));
    assert_eq!(rt.state.b.current().pinned, vec![TabId(3), TabId(4)]);

    // 4. Unpin tab-3 back to today's list.
    let tab5 = rect_of(&rt, "tab-5");
    lift(&mut rt, "pin-3");
    drop_at(&mut rt, (tab5[0] + 60.0, tab5[1] + 6.0));
    assert_eq!(rt.state.b.current().pinned, vec![TabId(4)]);
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(5)]);
}

/// Compact (720×480) left and right sidebars keep Space dots horizontal and invariant, center the
/// floating favicon cleanly above target dots inside window bounds, agree between inline and live
/// overlay positioning, and preserve on-page split drop previews.
#[test]
fn compact_left_and_right_sidebar_drag_and_split_preview_parity() {
    for (label, side) in [("compact-left", "left"), ("compact-right", "right")] {
        let mut s = State::demo();
        s.config.sidebar.side = side.into();
        s.bar_inline = true;
        lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = App::new(lointain::spec()).headless_runtime((720.0, 480.0), Env::new(true, 1.0));
        settle(&mut rt);

        let id1 = rt.state.b.spaces[0].id;
        let id2 = rt.state.b.spaces[1].id;
        let id3 = rt.state.b.spaces[2].id;
        let k1 = format!("space-{}", id1.0);
        let k2 = format!("space-{}", id2.0);
        let k3 = format!("space-{}", id3.0);
        let rest1 = rect_of(&rt, &k1);
        let rest2 = rect_of(&rt, &k2);
        let rest3 = rect_of(&rt, &k3);
        assert!((rest1[1] - rest2[1]).abs() < 0.05 && (rest2[1] - rest3[1]).abs() < 0.05, "{label}: dots horizontal");
        if side == "right" {
            assert!(rest1[0] >= 720.0 - 252.0, "{label}: dots sit inside right sidebar");
        } else {
            assert!(rest3[0] + rest3[2] <= 252.0, "{label}: dots sit inside left sidebar");
        }

        let tabs = rt.state.b.current().tabs.clone();
        let tab_key = format!("tab-{}", tabs[0].0);
        lift(&mut rt, &tab_key);
        let (x2, y2) = (rest2[0] + rest2[2] / 2.0, rest2[1] + rest2[3] / 2.0);
        rt.pointer_move(x2, y2);
        settle_held(&mut rt);

        assert_rect_eq(rect_of(&rt, &k1), rest1, &format!("{label} space-1"));
        assert_rect_eq(rect_of(&rt, &k2), rest2, &format!("{label} space-2"));
        assert_rect_eq(rect_of(&rt, &k3), rest3, &format!("{label} space-3"));
        let fav = rect_of(&rt, "lifted");
        assert!(fav[0] >= 0.0 && fav[0] + fav[2] <= 720.0, "{label}: favicon fits 720pt width: {fav:?}");
        assert!(fav[1] >= 0.0 && fav[1] + fav[3] <= rest2[1] - 4.0, "{label}: favicon sits cleanly above Work dot: {fav:?}");
        assert!((fav[0] + fav[2] / 2.0 - x2).abs() < 1.0, "{label}: favicon centered above Work dot");
        // Verify inline and live overlay positioning agree identically.
        let d = rt.state.drag.unwrap();
        assert_eq!(
            rt.presented("lifted").unwrap().0,
            fav,
            "{label}: presented lifted rect matches"
        );
        assert!(
            !rt.state.drag_overlay_shown,
            "{label}: hovering a Space dot inside the sidebar does not trigger page overlay"
        );
        assert_eq!(d.over, Some(lointain::drag::Spot::Space(id2)));

        // Pull onto the page card: approved split drop preview activates and lifted hands off.
        let card = rt.state.slot.unwrap();
        rt.pointer_move(card[0] + card[2] * 0.75, card[1] + card[3] * 0.5);
        for _ in 0..12 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.state.drop_preview.is_some(), "{label}: on-page split preview activates");
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("lifted") && !e.exiting), "{label}: lifted hands off to split preview");
        key(&mut rt, Key::Escape, false);
        settle(&mut rt);
        assert_rect_eq(rect_of(&rt, &k2), rest2, &format!("{label} after cancel"));
    }
}

/// Under reduced motion, hovering a target Space dot snaps its center dot scale immediately on
/// the first frame while keeping Space dot coordinates invariant.
#[test]
fn reduced_motion_snaps_space_dot_scale_immediately() {
    let mut s = State::demo();
    s.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    rt.set_system_reduced_motion(true);
    settle(&mut rt);

    let id2 = rt.state.b.spaces[1].id;
    let k2 = format!("space-{}", id2.0);
    let dk2 = format!("space-dot-{}", id2.0);
    let rest2 = rect_of(&rt, &k2);
    let tabs = rt.state.b.current().tabs.clone();
    lift(&mut rt, &format!("tab-{}", tabs[0].0));
    rt.pointer_move(rest2[0] + rest2[2] / 2.0, rest2[1] + rest2[3] / 2.0);
    // Single frame: under reduced motion the scale lands immediately at 1.32 without tweening.
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert_rect_eq(rect_of(&rt, &k2), rest2, "reduced motion dot stays stationary");
    let scale = rt.presented_pose(&dk2).expect("work center dot").scale();
    assert!((scale - 1.32).abs() < 0.02, "reduced motion snaps scale to 1.32 immediately (got {scale})");
    key(&mut rt, Key::Escape, false);
    settle(&mut rt);
}

/// Private boundaries during horizontal-dot drag:
/// - In Private Night, normal Space dots stay horizontal and stationary, never highlight, and
///   reject drops of private tabs; reordering within Private still works with no overlay text.
/// - In a normal Space while Private is open, dragging a normal tab over the Private mask dot
///   never highlights or drops into Private.
#[test]
fn private_boundary_blocks_cross_space_drag_both_ways_while_keeping_dots_invariant() {
    let world = World { window_frame: Some([100.0, 80.0, 1320.0, 860.0]), ..World::default() };
    let (mut rt, _replay) = app_with(started(5, THIRD), world, three_tabs());
    settle(&mut rt);

    // Open a private session with two private tabs.
    private_key(&mut rt);
    open_from_bar(&mut rt, HOME);
    open_from_bar(&mut rt, NEXT);
    settle(&mut rt);
    let priv_space = rt.state.b.active_space;
    let priv_tabs = rt.state.b.current().tabs.clone();
    let rest1 = rect_of(&rt, "space-1");
    let rest2 = rect_of(&rt, "space-2");
    let rest_priv = rect_of(&rt, &format!("space-{}", priv_space.0));

    // 1. Inside Private Night: dragging a private tab over normal Space dots does nothing.
    lift(&mut rt, &format!("tab-{}", priv_tabs[1].0));
    rt.pointer_move(rest2[0] + rest2[2] / 2.0, rest2[1] + rest2[3] / 2.0);
    settle_held(&mut rt);
    assert_rect_eq(rect_of(&rt, "space-1"), rest1, "private drag space-1");
    assert_rect_eq(rect_of(&rt, "space-2"), rest2, "private drag space-2");
    assert_rect_eq(rect_of(&rt, &format!("space-{}", priv_space.0)), rest_priv, "private drag private dot");
    assert_eq!(rt.state.drag.unwrap().over, None, "normal space dot never becomes a drop target in Private");
    assert!((rt.presented_pose("space-dot-2").unwrap().scale() - 1.0).abs() < 0.02, "normal space dot does not enlarge in Private");
    drop_at(&mut rt, (rest2[0] + rest2[2] / 2.0, rest2[1] + rest2[3] / 2.0));
    assert_eq!(rt.state.b.tab(priv_tabs[1]).unwrap().space, priv_space, "private tab never leaves Private");

    // 2. Reordering inside Private Night still works with thin insertion line and no overlay text.
    let p0 = rect_of(&rt, &format!("tab-{}", priv_tabs[0].0));
    lift(&mut rt, &format!("tab-{}", priv_tabs[1].0));
    rt.pointer_move(p0[0] + 60.0, p0[1] + 6.0);
    settle_held(&mut rt);
    assert!(rt.presented("slot-line").is_some() && rt.presented("slot-dot").is_some());
    assert!(texts_in(&rt, "lifted").is_empty());
    drop_at(&mut rt, (p0[0] + 60.0, p0[1] + 6.0));
    assert_eq!(rt.state.b.current().tabs, vec![priv_tabs[1], priv_tabs[0]]);

    // 3. Switch back to normal space Personal: dragging a normal tab over the Private mask dot does nothing.
    click_key(&mut rt, "space-1");
    settle(&mut rt);
    let normal_tab = rt.state.b.current().tabs[0];
    lift(&mut rt, &format!("tab-{}", normal_tab.0));
    rt.pointer_move(rest_priv[0] + rest_priv[2] / 2.0, rest_priv[1] + rest_priv[3] / 2.0);
    settle_held(&mut rt);
    assert_eq!(rt.state.drag.unwrap().over, None, "Private mask dot never accepts a normal tab");
    drop_at(&mut rt, (rest_priv[0] + rest_priv[2] / 2.0, rest_priv[1] + rest_priv[3] / 2.0));
    assert_eq!(rt.state.b.tab(normal_tab).unwrap().space, lointain_core::SpaceId(1), "normal tab never enters Private");
}

// ---- sleeping tabs (the flows in full: tests/sleeping_tabs.rs) ----------------------------------

/// A tab out of view for two hours (`[tabs] sleep_after`, on Rune's clock) is asked whether it
/// is busy; on "not busy" its page is closed and its row stays, saying it is asleep. Chromium's
/// `Closed` for that page does not close the tab, and ⇧⌘T has nothing to reopen. Selecting it
/// makes the page again. Chromium is scripted here (the question and its answer are trace
/// steps); no trace was recorded for it yet.
#[test]
fn a_tab_out_of_view_for_two_hours_sleeps_and_keeps_its_row() {
    let (home, next) = (format!("http://{HOME}"), format!("http://{NEXT}"));
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 4, url: next.clone() }),
        // ⌘1 shows tab 3 (its page is made); it loads; ⌘2 goes back to tab 4.
        Step::Sent(Command::CreateTab { tab: 3, url: home.clone() }),
        Step::Sent(Command::FocusPage(3)),
        Step::Got(Event::Title(3, "Home".into())),
        Step::Got(Event::Loading { tab: 3, loading: false, back: false, forward: false, secure: false }),
        Step::Sent(Command::FetchFavicon { tab: 3, url: "http://127.0.0.1:47183/favicon.ico".into() }),
        Step::Sent(Command::FocusPage(4)),
        // Two hours out of view: asked, not busy, closed.
        Step::Sent(Command::AskBusy { tab: 3, req: 1 }),
        Step::Got(Event::Busy { tab: 3, req: 1, busy: false }),
        Step::Sent(Command::CloseTab(3)),
        Step::Got(Event::Closed(3)),
        // ⌘1 again: awake.
        Step::Sent(Command::CreateTab { tab: 3, url: home.clone() }),
        Step::Sent(Command::FocusPage(3)),
    ];
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME, NEXT]));
    settle(&mut rt);
    key(&mut rt, Key::Command('1'), true);
    settle(&mut rt);
    key(&mut rt, Key::Command('2'), true);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(4)));
    assert!(!rt.state.is_asleep(TabId(3)));
    // Its page has a fresh Snapshot already (as after a hover), so it sleeps with no capture
    // (the last Snapshot before sleep is in tests/sleeping_tabs.rs).
    rt.update(|s, _| s.hover_preview.seed_thumbnail(TabId(3), home.clone(), rune::Pixels::from_rgba(1, 1, vec![0; 4]), 4));

    // Just short of two hours: still awake, nothing asked.
    rt.frame(119.0 * 60.0);
    settle(&mut rt);
    assert_eq!(replay.borrow().expected(), Some(&Command::AskBusy { tab: 3, req: 1 }), "not asked before two hours");

    rt.frame(2.0 * 60.0);
    settle(&mut rt);
    assert!(rt.state.is_asleep(TabId(3)), "asked, not busy: asleep");
    assert!(!rt.state.created.contains(&TabId(3)));
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4)], "the row stays after Chromium's Closed");
    assert!(rt.state.closed.is_empty(), "⇧⌘T has nothing to reopen");
    assert_eq!(texts_in(&rt, "tab-3"), vec!["Home"], "its title stays");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("tab-3") && e.label.as_deref() == Some("Home, asleep")), "the row says it is asleep");

    key(&mut rt, Key::Command('1'), true);
    settle(&mut rt);
    assert!(!rt.state.is_asleep(TabId(3)));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("tab-3") && e.label.as_deref() == Some("Home")));
    played_to_the_end(&replay, "sleep after two hours, wake on select");
}

/// A busy page is not put to sleep, and a `Closed` for a page the app did not close for sleep
/// still closes its tab. "Sleep other tabs" (the command, here by its id as a key would send
/// it) closes every page of the space that is out of view, with no question, and says how many.
#[test]
fn a_busy_page_stays_awake_and_sleep_other_tabs_says_how_many() {
    const FIND: &str = "127.0.0.1:47183/find.html";
    let (home, next, find) = (format!("http://{HOME}"), format!("http://{NEXT}"), format!("http://{FIND}"));
    let loaded = |tab| Step::Got(Event::Loading { tab, loading: false, back: false, forward: false, secure: false });
    let icon = |tab| Step::Sent(Command::FetchFavicon { tab, url: "http://127.0.0.1:47183/favicon.ico".into() });
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 5, url: find.clone() }),
        Step::Sent(Command::CreateTab { tab: 3, url: home.clone() }),
        Step::Sent(Command::FocusPage(3)),
        loaded(3),
        icon(3),
        Step::Sent(Command::CreateTab { tab: 4, url: next.clone() }),
        Step::Sent(Command::FocusPage(4)),
        loaded(4),
        icon(4),
        Step::Sent(Command::FocusPage(5)),
        // Two hours: both asked, in tab order. Tab 3 is busy (it plays), tab 4 does not answer.
        Step::Sent(Command::AskBusy { tab: 3, req: 1 }),
        Step::Got(Event::Busy { tab: 3, req: 1, busy: true }),
        Step::Sent(Command::AskBusy { tab: 4, req: 2 }),
        // Sleep other tabs: both closed, explicitly.
        Step::Sent(Command::CloseTab(3)),
        Step::Sent(Command::CloseTab(4)),
    ];
    let (mut rt, replay) = app_with(steps, World::default(), session(&[HOME, NEXT, FIND]));
    settle(&mut rt);
    for n in ['1', '2', '3'] {
        key(&mut rt, Key::Command(n), true);
        settle(&mut rt);
    }
    rt.frame(121.0 * 60.0);
    settle(&mut rt);
    assert!(!rt.state.is_asleep(TabId(3)), "a busy page stays awake");
    assert!(!rt.state.is_asleep(TabId(4)), "a page that did not answer stays awake");
    assert!(rt.state.created.contains(&TabId(3)) && rt.state.created.contains(&TabId(4)));

    // Both pages have a fresh Snapshot already, so they sleep with no capture.
    rt.update(|s, _| {
        for (id, url) in [(3, home.clone()), (4, next.clone())] {
            s.hover_preview.seed_thumbnail(TabId(id), url, rune::Pixels::from_rgba(1, 1, vec![0; 4]), 4);
        }
    });
    shortcut(&mut rt, &replay, "tabs.sleep_others");
    assert!(rt.state.is_asleep(TabId(3)) && rt.state.is_asleep(TabId(4)));
    assert!(!rt.state.is_asleep(TabId(5)), "the tab in view stays awake");
    assert_eq!(rt.state.visible_toast().map(|t| t.message.clone()), Some("2 tabs asleep".into()));
    // Chromium's news of the two closed pages: the rows stay.
    deliver(&mut rt, &replay, Event::Closed(3));
    deliver(&mut rt, &replay, Event::Closed(4));
    assert_eq!(rt.state.b.current().tabs, vec![TabId(3), TabId(4), TabId(5)]);
    assert!(rt.state.closed.is_empty());
    played_to_the_end(&replay, "busy stays awake, sleep other tabs");

    // One awake tab out of view: the note counts one. None: it says so, and closes nothing.
    let sent = replay.borrow().sent.len();
    rt.update(|s, _| s.select(TabId(3)));
    settle(&mut rt);
    shortcut(&mut rt, &replay, "tabs.sleep_others");
    assert_eq!(rt.state.visible_toast().map(|t| t.message.clone()), Some("1 tab asleep".into()));
    assert!(rt.state.is_asleep(TabId(5)));
    shortcut(&mut rt, &replay, "tabs.sleep_others");
    assert_eq!(rt.state.visible_toast().map(|t| t.message.clone()), Some("No other tab is awake here".into()));
    assert_eq!(replay.borrow().sent[sent..].iter().filter(|c| matches!(c, Command::CloseTab(_))).count(), 1);

    // A page that closes itself still closes its tab (it was not closed for sleep).
    deliver(&mut rt, &replay, Event::Closed(5));
    deliver(&mut rt, &replay, Event::Closed(3));
    assert!(rt.state.b.tab(TabId(3)).is_none(), "a page that closed itself closes its tab");
    assert!(rt.state.b.tab(TabId(5)).is_some(), "the slept tab's row stays");
}
