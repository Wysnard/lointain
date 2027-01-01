use super::*;

/// Plays a trace's commands into real Chromium and checks its events still come back (see
/// [`seam::check`]). Call after [`boot`], instead of starting the app. The bool says if it
/// ever became the active app or showed a window (it should not: see [`hidden`]).
#[cfg(target_os = "macos")]
pub fn check_trace(steps: &[seam::Step], data_dir: PathBuf, timeout: std::time::Duration) -> Result<(seam::CheckReport, bool), String> {
    hidden(data_dir, |engine, turn| seam::check(steps, engine, turn, timeout))
}

/// Runs `f` against Chromium started hidden: no tab window ever shows, and the process cannot
/// become the active app, so it takes no focus from the people and agents using the Mac.
#[cfg(target_os = "macos")]
pub fn run_hidden<R>(data_dir: PathBuf, f: impl FnOnce(&mut dyn seam::Engine, &mut dyn FnMut()) -> R) -> Result<(R, bool), String> {
    hidden(data_dir, f)
}

/// Records what real Chromium answers to `commands` (see [`seam::record`]), hidden, as
/// [`check_trace`] runs it. Call after [`boot`], instead of starting the app.
#[cfg(target_os = "macos")]
pub fn record_trace(commands: &[seam::Command], data_dir: PathBuf, quiet: std::time::Duration, max: std::time::Duration, failing_url: Option<&str>) -> Result<(seam::Recording, bool), String> {
    hidden(data_dir, |engine, turn| seam::record_expecting(commands, engine, turn, quiet, max, failing_url))
}

/// Runs `f` against Chromium started hidden: no tab window ever shows, and the process cannot
/// become the active app, so it takes no focus from the people and agents using the Mac.
/// `f` gets the engine and a `turn` that lets Chromium work. Also returns whether the process
/// became active or showed a window anyway.
#[cfg(target_os = "macos")]
fn hidden<R>(data_dir: PathBuf, f: impl FnOnce(&mut dyn seam::Engine, &mut dyn FnMut()) -> R) -> Result<(R, bool), String> {
    mac::stay_in_background();
    // Unpacked folders in `LOINTAIN_HIDDEN_EXTENSIONS` (colon-separated) load as the live app
    // loads `config.toml`'s: `scripts/check-ext-api.sh` drives Chromium's extension management
    // against one. Unset (the trace check, the CLI), none load.
    let extensions = std::env::var("LOINTAIN_HIDDEN_EXTENSIONS")
        .map(|v| v.split(':').filter(|p| !p.is_empty()).map(PathBuf::from).collect())
        .unwrap_or_default();
    // `LOINTAIN_HIDDEN_SEED=1,2`: start those jars as a copy of the original profile, as an
    // upgraded session does; `LOINTAIN_HIDDEN_WIPE=1`: empty the original profile as after a
    // reset of its space (scripts/check-jar-upgrade.sh). Unset, no jar folder is touched.
    let wipe = std::env::var("LOINTAIN_HIDDEN_WIPE").is_ok_and(|v| v == "1");
    let jars = std::env::var("LOINTAIN_HIDDEN_SEED").ok().filter(|v| !v.is_empty() || wipe).or(wipe.then(String::new)).map(|v| {
        let seed: Vec<u64> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        Jars { dropped: vec![], seed, wipe_original: wipe }
    });
    start(Options { data_dir, mute_audio: true, mock_keychain: true, hidden: true, extensions, bench: false, background: false, save_passwords: false, jars })?;
    let mut intruded = false;
    let r = {
        let mut turn = || {
            mac::run_loop_for(0.01);
            pump();
            intruded |= app_active();
        };
        f(&mut seam::Cef, &mut turn)
    };
    ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    TABS.with(|t| {
        for tab in t.borrow().values() {
            intruded |= tab.ns.as_ref().is_some_and(|n| n.isVisible());
        }
    });
    shutdown();
    Ok((r, intruded))
}

/// What one perf bench run measured.
#[derive(Clone, Debug, Default)]
pub struct BenchRun {
    /// The page's own report: rAF gaps (p50/p95/p99/max ms), janky frames, wheels, moves.
    pub page: String,
    /// [`perf_line`] at the end: how late Chromium's work ran.
    pub pump: String,
    /// It became the active app or took the key window (it must not).
    pub intruded: bool,
}

/// The perf bench: loads `url` in a real, drawing page window placed behind every other window
/// (the app never activates, so it takes no focus), then for `secs` scrolls it with wheel
/// events and moves the pointer over it at 120 Hz, as a trackpad does, through Chromium's
/// browser-side input path, while `ui_load_ms` of work per 16 ms frame stands in for the
/// browser UI drawing on the same thread. The page measures its own animation frames.
/// Call after [`boot`], instead of starting the app.
#[cfg(target_os = "macos")]
pub fn bench(url: &str, data_dir: PathBuf, secs: f64, ui_load_ms: f64) -> Result<BenchRun, String> {
    use std::time::{Duration, Instant};
    mac::bench_policy();
    mac::stalls::start();
    start(Options { data_dir, mute_audio: true, mock_keychain: true, hidden: true, extensions: vec![], bench: true, background: false, save_passwords: false, jars: None })?;
    heartbeat();
    let turn = |d: f64| mac::run_loop_for(d);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ready() {
        turn(0.01);
        if Instant::now() > deadline {
            return Err("Chromium did not start within 20 s".into());
        }
    }
    const KEY: PageKey = PageKey::Tab(TabId(1));
    create_tab(KEY, url);
    let (w, h) = (1100.0, 760.0);
    let Some(ns) = TABS.with(|t| t.borrow().get(&KEY).and_then(|w| w.ns.clone())) else {
        return Err("no page window".into());
    };
    if let Some(r) = mac::screen_areas().first() {
        let rect = Rect { x: r[0] as i32 + 40, y: r[1] as i32 + 40, width: w as i32, height: h as i32 };
        TABS.with(|t| t.borrow().get(&KEY).map(|tab| tab.window.set_bounds(Some(&rect))));
    }
    mac::order_back(&ns);
    with_browser(KEY, |b| {
        if let Some(h) = b.host() {
            h.was_hidden(0);
        }
    });
    // Wait for the load, then let it settle.
    let mut loaded = false;
    let deadline = Instant::now() + Duration::from_secs(15);
    while !loaded && Instant::now() < deadline {
        turn(0.01);
        loaded = take_events().iter().any(|e| matches!(e, Event::Loading { loading: false, .. }));
    }
    if !loaded {
        return Err(format!("{url} did not load within 15 s"));
    }
    // `LOINTAIN_BENCH_SPLIT=1`: a split view, a second heavy page (its video and canvas running)
    // beside the one scrolled, both drawing. The scrolled page keeps its size, so the numbers
    // compare with a single page's.
    const OTHER: PageKey = PageKey::Tab(TabId(2));
    let split = std::env::var("LOINTAIN_BENCH_SPLIT").is_ok_and(|v| v == "1");
    if split {
        create_tab(OTHER, url);
        if let (Some(r), Some(other)) = (mac::screen_areas().first(), TABS.with(|t| t.borrow().get(&OTHER).and_then(|w| w.ns.clone()))) {
            let rect = Rect { x: r[0] as i32 + 40 + w as i32 + 8, y: r[1] as i32 + 40, width: w as i32, height: h as i32 };
            TABS.with(|t| t.borrow().get(&OTHER).map(|tab| tab.window.set_bounds(Some(&rect))));
            mac::order_back(&other);
        }
        with_browser(OTHER, |b| {
            if let Some(h) = b.host() {
                h.was_hidden(0);
            }
        });
        let mut loaded = false;
        let deadline = Instant::now() + Duration::from_secs(15);
        while !loaded && Instant::now() < deadline {
            turn(0.01);
            loaded = take_events().iter().any(|e| matches!(e, Event::Loading { tab: OTHER, loading: false, .. }));
        }
        if !loaded {
            return Err(format!("{url} did not load beside within 15 s"));
        }
        eprintln!("bench: split, a second page beside the scrolled one");
    }
    let settle = Instant::now() + Duration::from_millis(800);
    while Instant::now() < settle {
        turn(0.01);
    }
    if split {
        // The page beside plays its video and animates, as the scrolled one does.
        with_browser(OTHER, |b| {
            if let Some(f) = b.main_frame() {
                f.execute_java_script(Some(&CefString::from("window.__benchStart()")), Some(&CefString::from("")), 0);
            }
        });
    }
    let js = |code: &str| {
        with_browser(KEY, |b| {
            if let Some(f) = b.main_frame() {
                f.execute_java_script(Some(&CefString::from(code)), Some(&CefString::from("")), 0);
            }
        })
    };
    // Measure from here: reset the pump's lateness so page load does not count.
    *LATENESS.lock().unwrap() = pump::Lateness::new();
    mac::MOVES_DROPPED.store(0, Ordering::Relaxed);
    mac::stalls::reset();
    js("window.__benchStart()");
    let start = Instant::now();
    let mut next_input = start;
    let mut next_frame = start;
    let mut n = 0u64;
    let mut intruded = false;
    while start.elapsed().as_secs_f64() < secs {
        let now = Instant::now();
        if now >= next_input {
            // A trackpad flick through a feed: 1.5 s down, then 1.5 s up, 120 events a second,
            // each a gesture phase (began, changed..., ended), the pointer drifting with it.
            let step = n % 180;
            let down = (n / 180) % 2 == 0;
            let phase = match step {
                0 => 1,
                179 => 4,
                _ => 2,
            };
            let at = (300.0 + ((n * 7) % 500) as f64, 200.0 + ((n * 3) % 300) as f64);
            mac::post_move(&ns, at);
            mac::post_scroll(&ns, at, if down { -12 } else { 12 }, phase);
            n += 1;
            next_input += Duration::from_micros(8_333);
        }
        if ui_load_ms > 0.0 && now >= next_frame {
            // The browser UI's frame: busy on the main thread, as a draw is.
            let until = Instant::now() + Duration::from_secs_f64(ui_load_ms / 1000.0);
            while Instant::now() < until {
                std::hint::spin_loop();
            }
            next_frame += Duration::from_micros(16_667);
        }
        intruded |= app_active() || ns.isKeyWindow();
        turn(0.001);
    }
    let pump = perf_line();
    js("window.__benchStop()");
    let mut page = String::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while page.is_empty() && Instant::now() < deadline {
        turn(0.01);
        for e in take_events() {
            // The scrolled page's report only (a split's other page never stops measuring).
            if let Event::Title(k, t) = e
                && k == KEY
                && let Some(r) = t.strip_prefix("BENCH:")
            {
                page = r.to_string();
            }
        }
    }
    shutdown();
    if page.is_empty() {
        return Err("the page sent no report".into());
    }
    Ok(BenchRun { page, pump, intruded })
}

/// Sends a key press to `key`'s page as if typed (test runs): through AppKit's event path, so
/// the browser's own shortcuts get it first, exactly as with a real keyboard. `mac` is the macOS
/// key code, `ch` the character, `mods` Chromium's modifier bits.
/// `repeats`: how many times the key repeats before it is let go (a held key).
///
/// The key is posted once the page takes keys: on screen, with Chromium's view first responder,
/// and outside a background run in the key window. `[poke] keys` lines say when a page did not
/// as typing began, when a key then waits and why, and which are given up (`keys lost`).
pub fn send_key(key: PageKey, mac: u16, ch: char, mods: u32, repeats: u32) {
    // Looked at before this call asks, as a person starting to type finds the page: asking first
    // could hide one that had lost the keys. A word's later keys are no news.
    #[cfg(target_os = "macos")]
    if !PENDING_KEY.with(|p| p.borrow().iter().any(|t| t.key == key))
        && let Err(why) = page_takes_keys(key)
    {
        let asked = match FOCUS_ASKED.get() {
            Some((last, at)) if last == key => format!("the app asked it to {} ms before", at.elapsed().as_millis()),
            _ => "the app's last focus request was not for it".into(),
        };
        let background = if is_background() { ", in a background run" } else { "" };
        eprintln!("[poke] keys: page {key} did not take them as typing began: {why} ({asked}{background})");
    }
    focus_page(key);
    // Chromium gives its view the keys a moment after the focus call. Queued in order (a word
    // typed at once keeps every letter), each 150 ms after its focus call.
    PENDING_KEY.with(|p| p.borrow_mut().push_back(Typed { key, mac, ch, mods, repeats, waiting: None }));
    #[cfg(target_os = "macos")]
    mac::on_main_after(150, send_pending_key);
}

/// A real key into whichever of the app's windows has the keys (the browser window when none has,
/// as in a background run), through AppKit, held down for `repeats` repeats. Live checks only.
pub fn press_in_key_window(mac: u16, ch: char, mods: u32, repeats: u32) {
    #[cfg(target_os = "macos")]
    if let Some(w) = mac::key_window().or_else(parent) {
        mac::post_key(&w, mac, ch, mods, repeats);
    }
}

/// Modifiers going down or up over `key`'s page (`mods` as in [`send_key`], 0 for none), then a
/// letter with them if there is one, through the app class as from a real keyboard. Live checks only.
pub fn hold_modifiers(key: PageKey, mods: u32, letter: Option<(u16, char)>) {
    #[cfg(target_os = "macos")]
    if let Some(ns) = TABS.with(|t| t.borrow().get(&key).and_then(|w| w.ns.clone())) {
        mac::post_modifiers(&ns, mods, letter);
    }
}

/// A key on its way to a page.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct Typed {
    key: PageKey,
    mac: u16,
    ch: char,
    mods: u32,
    repeats: u32,
    /// Since when it has waited for the page.
    waiting: Option<std::time::Instant>,
}

thread_local! {
    static PENDING_KEY: std::cell::RefCell<std::collections::VecDeque<Typed>> = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
    static FOCUS_ASKED: std::cell::Cell<Option<(PageKey, std::time::Instant)>> = const { std::cell::Cell::new(None) };
}

/// The app's last focus request, for [`send_key`]'s report: a page's, or (`None`) its own UI's.
pub(crate) fn focus_asked(page: Option<PageKey>) {
    FOCUS_ASKED.set(page.map(|key| (key, std::time::Instant::now())));
}

/// The keys still waiting for their page.
pub fn keys_waiting() -> usize {
    PENDING_KEY.with(|p| p.borrow().len())
}

/// How long a key waits for its page before it is given up.
#[cfg(target_os = "macos")]
const KEYS_WITHIN: std::time::Duration = std::time::Duration::from_secs(2);

/// `key`'s page window, if it is on screen.
#[cfg(target_os = "macos")]
fn shown_page(key: PageKey) -> Option<NsWindow> {
    TABS.with(|t| t.borrow().get(&key).filter(|w| w.visible).and_then(|w| w.ns.clone()))
}

/// `key`'s page window, when a key posted to it now reaches the page as a person's would; else
/// why not.
#[cfg(target_os = "macos")]
fn page_takes_keys(key: PageKey) -> Result<NsWindow, String> {
    let page = shown_page(key).ok_or("its page is not on screen")?;
    let hosted = mac::hosted::place(&page);
    let first = hosted.as_ref().map_or(&page, |(w, _)| w).firstResponder().ok_or("nothing is first responder")?;
    let chromiums = first.downcast_ref::<objc2_app_kit::NSView>().is_some_and(|v| {
        v.class().name().to_bytes().ends_with(b"RenderWidgetHostViewCocoa") && hosted.as_ref().is_none_or(|(_, view)| v.isDescendantOf(view))
    });
    if !chromiums {
        return Err(format!("first responder is {}", first.class().name().to_string_lossy()));
    }
    // A background run has no key window: there the key goes to the page's window all the same.
    if !is_background() && !mac::is_key(&page) {
        return Err("its window is not key".into());
    }
    Ok(page)
}

extern "C" fn send_pending_key(_: *mut c_void) {
    // One call is queued for each key: none left means they were given up.
    let Some(key) = PENDING_KEY.with(|p| p.borrow().front().map(|t| t.key)) else { return };
    #[cfg(target_os = "macos")]
    ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    #[cfg(target_os = "macos")]
    {
        if let Some(page) = shown_page(key) {
            mac::focus(&page);
        }
        let why = match page_takes_keys(key) {
            Ok(page) => {
                let Some(t) = PENDING_KEY.with(|p| p.borrow_mut().pop_front()) else { return };
                let mut loading = false;
                with_browser(key, |b| loading = b.is_loading() != 0);
                if loading {
                    eprintln!("[poke] keys: {:?} posted to page {key} while it was loading", t.ch);
                }
                mac::post_key(&page, t.mac, t.ch, t.mods, t.repeats);
                return;
            }
            Err(why) => why,
        };
        let again = PENDING_KEY.with(|p| {
            let mut q = p.borrow_mut();
            let Some(t) = q.front_mut() else { return false };
            let Some(since) = t.waiting else {
                t.waiting = Some(std::time::Instant::now());
                eprintln!("[poke] keys late: page {key} does not take them yet: {why}");
                return true;
            };
            if since.elapsed() < KEYS_WITHIN {
                return true;
            }
            let before = q.len();
            q.retain(|t| t.key != key);
            eprintln!("[poke] keys lost: {} for page {key}: {why}", before - q.len());
            false
        });
        if again {
            give_keys_again(key);
            mac::on_main_after(50, send_pending_key);
        }
    }
}

/// Asks for the keys for `key`'s page again, once it is on screen. In a background run no window
/// becomes key, so Chromium never takes its view back: the view is made first responder here, as
/// `hosted::focus` does for a hosted page.
#[cfg(target_os = "macos")]
fn give_keys_again(key: PageKey) {
    let Some(page) = shown_page(key) else { return };
    focus_page(key);
    if is_background()
        && mac::hosted::view_of(&page).is_none()
        && let Some(view) = page.contentView().and_then(|v| mac::hosted::input_view(&v))
    {
        page.makeFirstResponder(Some(&view));
    }
}

thread_local! {
    /// A sideways swipe on its way: the events left to send (dx, fingers' phase, momentum phase).
    static SWIPE: std::cell::RefCell<std::collections::VecDeque<(i32, i64, i64)>> = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

/// Swipes sideways over the browser window at `at` (points from its content top-left) as two
/// fingers on a trackpad do: 14 moves of `dx` points with the fingers' phases at 120 Hz, then the
/// system's coasting (its momentum phases), handed to the view under `at` without moving the
/// pointer. Live checks only (`LOINTAIN_POKE=…:swipe=-8`).
pub fn drive_swipe(at: (f64, f64), dx: i32, late: bool) {
    let mut q = std::collections::VecDeque::new();
    q.push_back((0, 1, 0));
    for _ in 0..14 {
        q.push_back((dx, 2, 0));
    }
    q.push_back((0, 4, 0));
    if late {
        // The coasting held up half a second, as a busy main thread delivers it.
        for _ in 0..60 {
            q.push_back((0, -1, -1));
        }
    }
    let mut v = dx as f32 * 0.8;
    q.push_back((v as i32, 0, 1));
    for _ in 0..24 {
        v *= 0.88;
        q.push_back((v.round() as i32, 0, 2));
    }
    q.push_back((0, 0, 3));
    // A swipe still on its way keeps its fingers' events (a slow, busy run posts late) and loses
    // its coasting, which fingers touching down again end.
    let busy = SWIPE.with(|s| {
        let mut s = s.borrow_mut();
        let busy = !s.is_empty();
        s.retain(|&(_, phase, _)| phase > 0);
        s.extend(q);
        busy
    });
    SWIPE_AT.with(|a| a.set(at));
    #[cfg(target_os = "macos")]
    if !busy {
        mac::on_main_after(0, swipe_tick);
    }
}

thread_local! {
    static SWIPE_AT: std::cell::Cell<(f64, f64)> = const { std::cell::Cell::new((0.0, 0.0)) };
}

#[cfg(target_os = "macos")]
extern "C" fn swipe_tick(_: *mut c_void) {
    let Some((dx, phase, momentum)) = SWIPE.with(|s| s.borrow_mut().pop_front()) else { return };
    if phase < 0 {
        mac::on_main_after(8, swipe_tick);
        return;
    }
    if let Some(p) = parent() {
        mac::post_hscroll(&p, SWIPE_AT.with(|a| a.get()), dx, phase, momentum);
    }
    mac::on_main_after(8, swipe_tick);
}

/// Moves the real cursor to `at` over the browser window, through the window server (live
/// checks that need the pointer where a hand puts it; it moves the person's cursor).
pub fn move_real_pointer_to(at: (f64, f64)) {
    #[cfg(target_os = "macos")]
    if let Some(p) = parent() {
        mac::post_real_move(&p, at);
    }
}

/// Moves the real pointer to the top edge of the screen, `x` points from the browser window's left
/// (live check only).
pub fn move_real_pointer_to_top(x: f64) {
    #[cfg(target_os = "macos")]
    if let Some(p) = parent()
        && let Some([_, top, ..]) = mac::frame_top_left(&p)
    {
        mac::post_real_move(&p, (x, -top));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = x;
}

/// Clicks a button of the newest visible untitled window that is neither the browser window nor a
/// page (a Chromium dialog such as "Leave site?"), at `at` points from its top-left (live break
/// checks). Returns the window's number, or `None` when no such window shows.
pub fn click_dialog(at: (f64, f64)) -> Option<isize> {
    #[cfg(target_os = "macos")]
    {
        let mtm = objc2::MainThreadMarker::new()?;
        let p = parent().map(|p| p.windowNumber());
        let pages: Vec<isize> = TABS.with(|t| t.borrow().values().filter_map(|w| w.ns.as_ref().map(|n| n.windowNumber())).collect());
        let w = objc2_app_kit::NSApp(mtm)
            .windows()
            .iter()
            .filter(|w| w.isVisible() && w.alphaValue() > 0.01 && !w.title().to_string().starts_with("Lointain"))
            .filter(|w| Some(w.windowNumber()) != p && !pages.contains(&w.windowNumber()))
            .max_by_key(|w| w.windowNumber())?;
        let h = w.frame().size.height;
        mac::post_click(&w, objc2_foundation::NSPoint::new(at.0, h - at.1));
        Some(w.windowNumber())
    }
    #[cfg(not(target_os = "macos"))]
    None
}

/// Mouse input into the browser window's own UI (sidebar, bar, menus) at window points, through
/// AppKit (live break checks): see `mac::post_ui_mouse`.
pub fn ui_mouse(from: (f64, f64), to: (f64, f64), button: u8, cmd: bool, shift: bool, clicks: isize) {
    #[cfg(target_os = "macos")]
    if let Some(p) = parent() {
        mac::post_ui_mouse(&p, from, to, button, cmd, shift, clicks);
    }
}

/// Moves the pointer to `at` over the browser window, as far as it knows (live checks).
pub fn move_pointer_to(at: (f64, f64)) {
    #[cfg(target_os = "macos")]
    if let Some(p) = parent() {
        mac::post_move(&p, at);
    }
}

thread_local! {
    /// The live scroll drive: (tab, events left, events sent).
    static DRIVE: std::cell::Cell<Option<(PageKey, u32, u32)>> = const { std::cell::Cell::new(None) };
    /// When the drive's next event is due: ticks keep to a 120 Hz grid instead of drifting.
    static DRIVE_DUE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// Scrolls `key`'s page for `secs` as a trackpad flick through a feed does (120 events a
/// second, 1.5 s down then up, with gesture phases), from a main-queue timer, so the browser UI
/// runs as it does for a person. The page's `__benchStart`/`__benchStop` (tests/pages/bench.html)
/// run around it; with `LOINTAIN_PERF=1` the page's report and [`perf_line`] are printed at the
/// end. Live perf checks only (`LOINTAIN_POKE=…:scroll=6`).
pub fn drive_scroll(key: PageKey, secs: f64) {
    #[cfg(target_os = "macos")]
    mac::stalls::reset();
    *LATENESS.lock().unwrap() = pump::Lateness::new();
    #[cfg(target_os = "macos")]
    mac::MOVES_DROPPED.store(0, Ordering::Relaxed);
    eval(key, "window.__benchStart && window.__benchStart()");
    DRIVE.with(|d| d.set(Some((key, (secs * 120.0) as u32, 0))));
    DRIVE_DUE.with(|d| d.set(None));
    #[cfg(target_os = "macos")]
    mac::on_main_after(8, drive_tick);
}

#[cfg(target_os = "macos")]
extern "C" fn drive_tick(_: *mut c_void) {
    let Some((key, left, n)) = DRIVE.with(|d| d.get()) else { return };
    if left == 0 {
        DRIVE.with(|d| d.set(None));
        eprintln!("{}", perf_line());
        eval(key, "window.__benchStop && window.__benchStop()");
        return;
    }
    let step = n % 180;
    let phase = match step {
        0 => 1,
        179 => 4,
        _ => 2,
    };
    let down = (n / 180) % 2 == 0;
    ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    TABS.with(|t| {
        if let Some(ns) = t.borrow().get(&key).and_then(|w| w.ns.clone()) {
            let f = ns.frame();
            let at = (f.size.width * 0.3 + ((n * 7) % 300) as f64, f.size.height * 0.3 + ((n * 3) % 200) as f64);
            if std::env::var_os("LOINTAIN_PERF_PARENT_MOVES").is_some() {
                mac::post_parent_move(&ns, at);
            } else if std::env::var_os("LOINTAIN_PERF_REAL_POINTER").is_some() {
                mac::post_real_move(&ns, at);
            } else {
                mac::post_move(&ns, at);
            }
            mac::post_scroll(&ns, at, if down { -12 } else { 12 }, phase);
        }
    });
    DRIVE.with(|d| d.set(Some((key, left - 1, n + 1))));
    let now = std::time::Instant::now();
    let due = DRIVE_DUE.with(|d| d.get()).unwrap_or(now) + std::time::Duration::from_micros(8_333);
    DRIVE_DUE.with(|d| d.set(Some(due)));
    // Whole milliseconds: libdispatch's own rounding is spread over the grid by the due time.
    mac::on_main_after(due.saturating_duration_since(now).as_millis() as i64, drive_tick);
}

/// Clicks the middle of `key`'s page window through AppKit (test runs): what clicking the page
/// does to an open extension popup.
pub fn click_page(key: PageKey) {
    #[cfg(target_os = "macos")]
    ANCHOR_WIN.with(|a| {
        if let Some(a) = a.borrow_mut().take()
            && let Some(h) = a.browser.host()
        {
            h.close_browser(1);
        }
    });
    #[cfg(target_os = "macos")]
    if let Some(ns) = TABS.with(|t| t.borrow().get(&key).and_then(|w| w.ns.clone())) {
        let f = ns.frame();
        mac::post_click(&ns, objc2_foundation::NSPoint::new(f.size.width / 2.0, f.size.height / 2.0));
    }
}

/// Toggles native macOS Full Screen on Lointain's main browser window (live check only).
pub fn toggle_parent_fullscreen() {
    #[cfg(target_os = "macos")]
    if let Some(p) = parent() {
        p.toggleFullScreen(None);
    }
}

/// Shows macOS's full-screen strip again (live check only).
pub fn give_strip_back() {
    #[cfg(target_os = "macos")]
    mac::full_screen_strip::show();
}

/// Snapshot of fullscreen and traffic-light state for live checks (`LOINTAIN_POKE=…:fs?`).
pub fn fullscreen_diagnostics(key: Option<PageKey>) -> String {
    #[cfg(target_os = "macos")]
    {
        let p = parent();
        let parent_fs = p.as_ref().is_some_and(|w| mac::is_full_screen(w));
        let lights = p.as_ref().map(|w| mac::traffic_lights_visible(w)).unwrap_or([false; 3]);
        let strip = p.as_ref().map(|w| mac::full_screen_strip::describe(w)).unwrap_or_default();
        let parent_frame = p.as_ref().and_then(|w| mac::frame_top_left(w)).map(|r| r.map(f64::round));
        let page_frame = key.and_then(|k| {
            TABS.with(|t| t.borrow().get(&k).and_then(|w| w.ns.as_ref()).and_then(|ns| mac::frame_top_left(ns)))
        }).map(|r| r.map(f64::round));
        let html_fs = fullscreen_tab();
        if mac::hosted::on() {
            eprintln!("[hosted] {}", mac::hosted::describe());
        }
        format!("parent_fs={parent_fs} html_fs={html_fs:?} lights={lights:?} strip=({strip}) page_frame={page_frame:?} parent_frame={parent_frame:?}")
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = key;
        String::new()
    }
}
