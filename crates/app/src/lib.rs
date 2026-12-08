//! Lointain: Rune draws the browser; Chromium draws the page.

pub mod bar;
pub mod extensions;
pub mod files;
pub mod find;
pub mod icons;
pub mod look;
pub mod mods;
pub mod overlay;
pub mod poke;
pub mod state;
pub mod themes;
pub mod view;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use lointain_engine as engine;
use rune::{AppSpec, Cx, El, KeyEvent, Tx};
use state::State;

pub const WINDOW: (f32, f32) = (1320.0, 860.0);

thread_local! {
    /// The state `init` hands to Rune: built in `main` before the window exists.
    pub static INITIAL: RefCell<Option<State>> = const { RefCell::new(None) };
    pub static BAR_WINDOW: RefCell<Option<rune::WindowHandle>> = const { RefCell::new(None) };
}

/// Set from the watcher thread when a config file changed.
pub static FILES_CHANGED: AtomicBool = AtomicBool::new(false);

fn init() -> State {
    INITIAL.with(|i| i.borrow_mut().take()).unwrap_or_else(State::demo)
}

/// Named starting states for headless snapshots (`--scene NAME`).
pub const SCENES: &[(&str, fn(&mut State))] = &[
    ("demo", |_| {}),
    ("bar", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("wik");
    }),
    ("bar-empty", |s| {
        s.bar.open = true;
        s.bar_inline = true;
    }),
    ("start", |s| {
        // A space with no tabs: the start screen.
        if let Some(id) = s.b.spaces.iter().find(|sp| sp.tabs.is_empty() && sp.pinned.is_empty()).map(|sp| sp.id) {
            let _ = s.b.switch_space(id);
        }
    }),
    ("paper", |s| {
        s.theme = lointain_core::theme::parse(lointain_core::theme::bundled("paper").unwrap()).unwrap();
    }),
    ("paper-bar", |s| {
        s.theme = lointain_core::theme::parse(lointain_core::theme::bundled("paper").unwrap()).unwrap();
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("dark");
    }),
    ("moss", |s| {
        s.theme = lointain_core::theme::parse(lointain_core::theme::bundled("moss").unwrap()).unwrap();
        let w = s.b.spaces[1].id;
        s.b.switch_space(w).unwrap();
    }),
    ("ember", |s| {
        s.theme = lointain_core::theme::parse(lointain_core::theme::bundled("ember").unwrap()).unwrap();
    }),
    ("find", |s| {
        s.bar.open = true;
        s.bar.mode = state::BarMode::Find;
        s.bar.query = rune::TextEdit::new("browser");
        s.find.searched = "browser".into();
        s.find.found = Some(find::Found { count: 12, active: 3 });
        s.bar_inline = true;
    }),
    ("sidebar-sliding", |s| {
        s.sidebar = false;
        s.sidebar_shown = 0.45;
    }),
    ("no-sidebar", |s| {
        s.sidebar = false;
        s.sidebar_shown = 0.0;
    }),
];

fn root(s: &State, cx: &mut Cx<State>) -> El {
    let main = view::view(s, cx);
    if s.bar_inline && s.bar.open {
        // Headless snapshots draw the bar inside the main window (live, it has its own window).
        return rune::el().w_full().h_full().child(main).child(bar::view(s, cx).absolute(0.0, 0.0));
    }
    main
}

pub fn spec() -> AppSpec<State> {
    AppSpec { min_size: Some((720.0, 480.0)), scenes: SCENES, poll: Some(poll), on_key: Some(on_key), ..AppSpec::new("Lointain", WINDOW, init, root) }
}

/// Every frame: Chromium's news, file reloads, the page window's place, saving.
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if s.bar_window.is_none() {
        s.bar_window = BAR_WINDOW.with(|b| b.borrow_mut().take());
        if let Some(n) = s.bar_window.as_ref().and_then(|w| w.window_number()) {
            engine::exclude_from_parent(n);
        }
    }
    for e in engine::take_events() {
        changed |= s.on_engine(e, tx);
    }
    if engine::flush_pending() {
        s.shown = None;
    }
    follow_theme_appearance(s, tx);
    changed |= bar::settle_focus(s, tx);
    changed |= poke::poll(s, tx);
    changed |= find::poll(s);
    changed |= keychain_hint(s, tx);
    // With more tabs than fit, the one you are on is always in sight.
    let active = s.b.current().active;
    if active != s.revealed {
        s.revealed = active;
        if let Some(id) = active {
            tx.scroll_into_view(format!("tab-{}", id.0));
        }
    }
    // After everything that can toggle the sidebar this poll, so a toggle starts moving now.
    if s.step_sidebar(clock) {
        changed = true;
        tx.wake_after(Duration::ZERO);
    }
    if FILES_CHANGED.swap(false, Ordering::SeqCst) || std::mem::take(&mut s.reload_files) {
        s.reload();
        changed = true;
    }
    if s.bar.open
        && s.bar.first_frame_ms.is_none()
        && let Some(t) = s.bar.opened_at
    {
        // The first frame after the key: what the person waits for.
        s.bar.first_frame_ms = Some(t.elapsed().as_secs_f64() * 1000.0);
        changed = true;
    }
    if let Some((_, at, false)) = &s.notice {
        if at.elapsed() > Duration::from_secs(5) {
            s.notice = s.held_problem.take();
            changed = true;
        } else {
            tx.wake_after(Duration::from_millis(500));
        }
    }
    place_page(s);
    s.save_session();
    if changed {
        tx.animated();
    }
    changed
}

/// If no page has loaded several seconds after the first one started, Chromium is most likely
/// waiting on the macOS keychain, whose password prompt can open on another display or behind
/// a window. Say so once, instead of leaving a blank page.
fn keychain_hint(s: &mut State, tx: &mut Tx) -> bool {
    const WAIT: Duration = Duration::from_secs(8);
    let Some(at) = s.first_load else { return false };
    if !s.real_keychain || !s.nothing_loaded {
        return false;
    }
    if at.elapsed() < WAIT {
        tx.wake_after(WAIT - at.elapsed());
        return false;
    }
    s.first_load = None;
    s.warn("No page has loaded yet. macOS may be asking for your password for \"Chromium Safe Storage\", maybe on another display: choose Always Allow. If not, the network may just be slow.");
    eprintln!("lointain: no page loaded {}s after the first started: keychain prompt hint shown", WAIT.as_secs());
    true
}

/// Light themes get the light system appearance and dark themes the dark one, so the bar's
/// frosted material reads as the theme's surface instead of the Mac's own setting.
fn follow_theme_appearance(s: &mut State, tx: &mut Tx) {
    let dark = s.theme.dark();
    if s.scheme == Some(dark) {
        return;
    }
    let scheme = if dark { rune::ColorScheme::Dark } else { rune::ColorScheme::Light };
    tx.set_color_scheme(scheme);
    let Some(bar) = &s.bar_window else { return };
    bar.set_color_scheme(scheme);
    s.scheme = Some(dark);
}

/// Where the card is this frame. The laid-out slot is a frame old while the sidebar slides, so
/// the card is worked out from this frame's slide, as the view lays it out; the page then moves
/// with the card instead of trailing it. At rest it equals the laid-out slot; debug runs log
/// `[place] mismatch` when it does not.
fn card_rect(s: &State, laid: [f32; 4]) -> [f32; 4] {
    let g = s.theme.layout.gutter;
    let (win_w, win_h) = (laid[0] + laid[2] + g, laid[1] + laid[3] + g);
    let v = s.sidebar_shown.clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32| a + (b - a) * v;
    let x = s.theme.layout.sidebar_width * v + lerp(g, 0.0);
    let y = lerp(38.0, g);
    [x, y, (win_w - x - g).max(1.0), (win_h - y - g).max(1.0)]
}

fn place_page(s: &mut State) {
    if !s.engine_live {
        return;
    }
    let Some(laid) = s.slot else { return };
    let [x, y, w, h] = card_rect(s, laid);
    if s.sidebar_anim.is_none()
        && [x, y, w, h].iter().zip(laid).any(|(a, b)| (a - b).abs() > 0.5)
        && std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty())
    {
        eprintln!("[place] mismatch card={:?} laid={laid:?}", [x, y, w, h]);
    }
    // 1 pt inside the card's border, so the hairline stays visible around the page.
    let rect = [x + 1.0, y + 1.0, w - 2.0, h - 2.0];
    let target = (s.b.current().active.filter(|t| s.created.contains(t)), rect);
    if s.shown != Some(target) {
        if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
            eprintln!("[place] sidebar={:.3} rect={:?}", s.sidebar_shown, rect.map(|v| v.round()));
        }
        engine::set_parent_from_key_window_once();
        engine::show(target.0.map(|t| t.0), rect.map(|v| v as f64));
        s.shown = Some(target);
    }
}

/// Keys that reach the browser window itself (the page has its own handler in the engine).
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    use engine::Shortcut as K;
    let m = ev.mods;
    let k = if ev.is_command('t') && m.shift {
        K::ReopenTab
    } else if ev.is_command('t') || ev.is_command('k') {
        K::CommandBar
    } else if ev.is_command('f') {
        K::Find
    } else if ev.is_command('l') {
        K::EditUrl
    } else if ev.is_command('w') {
        K::CloseTab
    } else if ev.is_command('r') {
        K::Reload
    } else if ev.is_command('s') {
        K::ToggleSidebar
    } else if ev.is_command('[') {
        K::Back
    } else if ev.is_command(']') {
        K::Forward
    } else if let Some(n) = (1..=9u8).find(|n| ev.is_command((b'0' + n) as char)) {
        K::Number(n)
    } else if m.cmd && m.alt && m.shift && ev.key == rune::Key::Down {
        K::MoveTabDown
    } else if m.cmd && m.alt && m.shift && ev.key == rune::Key::Up {
        K::MoveTabUp
    } else if m.cmd && m.alt && ev.key == rune::Key::Down {
        K::NextTab
    } else if m.cmd && m.alt && ev.key == rune::Key::Up {
        K::PrevTab
    } else if m.cmd && m.alt && ev.key == rune::Key::Right {
        K::NextSpace
    } else if m.cmd && m.alt && ev.key == rune::Key::Left {
        K::PrevSpace
    } else if ev.key == rune::Key::Escape && s.bar.open {
        s.close_bar(tx);
        return true;
    } else {
        return false;
    };
    s.shortcut(k, tx);
    true
}

/// The command bar's window, sharing the browser's state.
pub fn bar_window() -> rune::SharedWindowSpec<State> {
    rune::SharedWindowSpec::new(overlay::KEY, "Lointain command bar", WINDOW, bar::view)
        .configured_options(rune::WindowOptions::launcher_panel())
        .on_key(bar::on_key)
        .on_focus(bar::on_focus)
}
