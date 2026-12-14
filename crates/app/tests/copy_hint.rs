//! Regression tests for the quiet, noninteractive `"Copy link"` shortcut discovery tooltip
//! (`crates/app/src/copy_hint.rs`).

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use lointain::copy_hint::{self, DELAY_SECS, DOMAIN_KEY, TOOLTIP_KEY};
use lointain::state::State;
use lointain_core::Browser;
use lointain_core::commands::Action;
use lointain_core::config::Config;
use lointain_core::keys::Keymap;
use lointain_core::theme::Theme;
use lointain_engine::Event;
use lointain_engine::seam::{Replay, World};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

fn unique_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lointain-copy-hint-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn app_in(dir: PathBuf, size: (f32, f32), reduced_motion: bool, tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(vec![]);
    replay.borrow_mut().world = World::default();
    let mut b = Browser::new("Personal");
    let sp = b.active_space;
    let t1 = b.new_tab(sp, "https://fieldnotes.travel/italy/the-dolomites").unwrap();
    b.tab_mut(t1).unwrap().title = "The Dolomites".into();
    b.tab_mut(t1).unwrap().loading = false;
    let t2 = b.new_tab(sp, "https://www.rust-lang.org/").unwrap();
    b.tab_mut(t2).unwrap().title = "Rust".into();
    b.tab_mut(t2).unwrap().loading = false;
    b.select_tab(t1).unwrap();
    b.new_space("Work");
    b.switch_space(sp).unwrap();

    let mut s = State::with(dir, Config::default(), Theme::default_theme(), b, vec![], Default::default(), engine);
    s.set_keymap(Keymap::default());
    s.secure.insert(t1, true);
    s.secure.insert(t2, true);
    s.bar_inline = true;
    tweak(&mut s);

    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.set_system_reduced_motion(reduced_motion);
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    (rt, replay)
}

fn app(tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    app_in(PathBuf::from("/nonexistent"), (1280.0, 800.0), false, tweak)
}

fn rect_of(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect)
}

fn info_of(rt: &Runtime<State>, key: &str) -> Option<rune::ElementInfo> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn tooltip_texts(rt: &Runtime<State>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(lbl) = info_of(rt, "copy-hint-label").and_then(|e| e.text) {
        out.push(lbl);
    }
    for idx in 0..8 {
        let key = format!("copy-hint-key-{idx}");
        let Some(r) = rect_of(rt, &key) else { break };
        if let Some(t) = rt.elements().into_iter().filter(|e| !e.exiting).find_map(|e| {
            let t = e.text?;
            let er = e.rect;
            let cx = er[0] + er[2] * 0.5;
            let cy = er[1] + er[3] * 0.5;
            (cx >= r[0] - 1.0 && cx <= r[0] + r[2] + 1.0 && cy >= r[1] - 1.0 && cy <= r[1] + r[3] + 1.0 && t != "PERSONAL").then_some(t)
        }) {
            out.push(t);
        }
    }
    out
}

fn hover_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("expected element {key:?}"));
    rt.pointer_move(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.frame(1.0 / 60.0);
}

fn hover_away(rt: &mut Runtime<State>) {
    rt.pointer_move(600.0, 400.0);
    rt.frame(1.0 / 60.0);
}

fn advance(rt: &mut Runtime<State>, secs: f64) {
    let steps = ((secs / 0.05).ceil() as usize).max(1);
    let dt = secs / steps as f64;
    for _ in 0..steps {
        rt.frame(dt);
    }
}

fn send_key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

fn redraws() -> u64 {
    lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws))
}

#[test]
fn hover_domain_shows_hint_after_650ms_and_dismisses_on_leave_and_escape() {
    let (mut rt, _replay) = app(|_| {});

    // No permanent copy button or simulation buttons exist in the UI.
    assert!(info_of(&rt, TOOLTIP_KEY).is_none());
    assert!(!rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("Simulate") || t.contains("Replay hint"))));

    // Hovering the editable domain portion starts the 650ms dwell timer.
    hover_key(&mut rt, DOMAIN_KEY);
    assert!(rt.state.copy_hint.is_pending());
    assert!(!rt.state.copy_hint.is_visible());
    assert!(info_of(&rt, TOOLTIP_KEY).is_none());

    // Still hidden at 550ms.
    advance(&mut rt, 0.55);
    assert!(rt.state.copy_hint.is_pending());
    assert!(info_of(&rt, TOOLTIP_KEY).is_none());

    // Appears once 650ms has elapsed with default ⇧⌘C individual keycaps.
    advance(&mut rt, 0.15);
    assert!(rt.state.copy_hint.is_visible());
    let tip = info_of(&rt, TOOLTIP_KEY).expect("tooltip visible");
    assert_eq!(tip.role, "tooltip");
    assert_eq!(tooltip_texts(&rt), vec!["Copy link", "⇧", "⌘", "C"]);
    assert!(info_of(&rt, "copy-hint-key-0").is_some());
    assert!(info_of(&rt, "copy-hint-key-1").is_some());
    assert!(info_of(&rt, "copy-hint-key-2").is_some());

    // Escape dismisses and suppresses rebound while pointer stays stationary.
    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.copy_hint.is_visible());
    assert!(info_of(&rt, TOOLTIP_KEY).is_none());
    advance(&mut rt, DELAY_SECS + 0.2);
    assert!(!rt.state.copy_hint.is_visible(), "must not rebound after Escape until fresh hover");

    // Leaving and hovering fresh arms and shows the hint again (mere hover never retires it).
    hover_away(&mut rt);
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.05);
    assert!(rt.state.copy_hint.is_visible());
    assert!(!rt.state.copy_hint.learned);

    // Leaving dismisses immediately.
    hover_away(&mut rt);
    assert!(!rt.state.copy_hint.is_visible());
    assert!(info_of(&rt, TOOLTIP_KEY).is_none());
}

#[test]
fn does_not_trigger_on_lock_or_zoom_and_does_not_interfere_with_clicks() {
    let (mut rt, _replay) = app(|s| {
        let active = s.b.current().active.unwrap();
        s.zoom.insert(active, lointain::zoom::ZoomLevel { percent: 125, can_in: true, can_out: true });
    });

    // Hovering lock (site-info-button) does not arm copy hint.
    hover_key(&mut rt, "site-info-button");
    advance(&mut rt, DELAY_SECS + 0.2);
    assert!(!rt.state.copy_hint.is_active());
    assert!(info_of(&rt, TOOLTIP_KEY).is_none());

    // Hovering zoom badge does not arm copy hint.
    hover_key(&mut rt, "zoom-badge");
    advance(&mut rt, DELAY_SECS + 0.2);
    assert!(!rt.state.copy_hint.is_active());

    // Hovering domain arms and shows hint; clicking lock opens site info and dismisses hint.
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.1);
    assert!(rt.state.copy_hint.is_visible());

    let lock = rect_of(&rt, "site-info-button").unwrap();
    rt.pointer_move(lock[0] + lock[2] * 0.5, lock[1] + lock[3] * 0.5);
    rt.pointer_down(lock[0] + lock[2] * 0.5, lock[1] + lock[3] * 0.5);
    rt.pointer_up(lock[0] + lock[2] * 0.5, lock[1] + lock[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.site_info.is_some());
    assert!(!rt.state.copy_hint.is_visible());

    // Close site info; click domain opens BarMode::Edit and dismisses hint.
    send_key(&mut rt, Key::Escape, Mods::default());
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.1);
    assert!(rt.state.copy_hint.is_visible());
    let dom = rect_of(&rt, DOMAIN_KEY).unwrap();
    rt.pointer_down(dom[0] + dom[2] * 0.5, dom[1] + dom[3] * 0.5);
    rt.pointer_up(dom[0] + dom[2] * 0.5, dom[1] + dom[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.bar.open);
    assert!(!rt.state.copy_hint.is_visible());
}

#[test]
fn customized_and_unbound_shortcuts_and_non_copyable_urls() {
    let actions: Vec<&str> = Action::ALL.iter().map(|a| a.id()).collect();

    // 1. Customized shortcut reflects exact configured chord keycaps.
    let (mut rt, _) = app(|s| {
        let km = Keymap::parse("\"page.copy_url\" = \"cmd+alt+k\"\n", &actions).unwrap();
        s.set_keymap(km);
    });
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.1);
    assert_eq!(tooltip_texts(&rt), vec!["Copy link", "⌥", "⌘", "K"]);

    // 2. Unbound shortcut shows no hint.
    let (mut rt, _) = app(|s| {
        let km = Keymap::parse("\"page.copy_url\" = \"\"\n", &actions).unwrap();
        s.set_keymap(km);
    });
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.2);
    assert!(!rt.state.copy_hint.is_active());
    assert!(info_of(&rt, TOOLTIP_KEY).is_none());

    // 3. No active tab (start screen) -> no hint.
    let (mut rt, _) = app(|s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        for t in tabs {
            let _ = s.b.close_tab(t);
        }
    });
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.2);
    assert!(!rt.state.copy_hint.is_active());

    // 4. Non-copyable URL (`about:blank`, invalid string) -> no hint, and shortcut does not retire.
    let (mut rt, _) = app(|s| {
        let active = s.b.current().active.unwrap();
        s.b.tab_mut(active).unwrap().url = "about:blank".into();
    });
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.2);
    assert!(!rt.state.copy_hint.is_active());

    send_key(&mut rt, Key::Command('c'), Mods { cmd: true, shift: true, ..Default::default() });
    assert!(!rt.state.copy_hint.learned, "invalid/about:blank URL must not retire the hint");
    assert!(rt.state.visible_toast().is_none(), "invalid/about:blank URL must not show copied toast");
}

#[test]
fn dismissal_on_navigation_tab_space_overlay_and_focus_changes() {
    let (mut rt, replay) = app(|_| {});

    // 1. Dismiss on navigation (Event::Url).
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.1);
    assert!(rt.state.copy_hint.is_visible());
    let active = rt.state.b.current().active.unwrap();
    replay.borrow_mut().deliver(Event::Url(active.0, "https://fieldnotes.travel/austria".into()));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.copy_hint.is_visible());

    // 2. Dismiss on tab switch.
    hover_away(&mut rt);
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.1);
    assert!(rt.state.copy_hint.is_visible());
    let other = rt.state.b.current().tabs[1];
    rt.state.select(other);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.copy_hint.is_visible());

    // 3. Dismiss on space switch.
    hover_away(&mut rt);
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.1);
    assert!(rt.state.copy_hint.is_visible());
    let work = rt.state.b.spaces[1].id;
    rt.state.switch_space(work);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.copy_hint.is_visible());
    let personal = rt.state.b.spaces[0].id;
    rt.state.switch_space(personal);
    rt.frame(1.0 / 60.0);

    // 4. Dismiss on window blur (on_focus(false)).
    hover_away(&mut rt);
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.1);
    assert!(rt.state.copy_hint.is_visible());
    rt.update(|s, tx| lointain::on_focus(s, false, tx));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.copy_hint.is_visible());

    // 5. Dismiss on CEF page focus (Event::PageFocused).
    hover_away(&mut rt);
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.1);
    assert!(rt.state.copy_hint.is_visible());
    let cur = rt.state.b.current().active.unwrap();
    replay.borrow_mut().world.key_page = Some(cur.0);
    replay.borrow_mut().deliver(Event::PageFocused(cur.0));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.copy_hint.is_visible());
}

#[test]
fn retires_only_on_real_keyboard_shortcut_not_menu_or_command_bar_and_persists_across_restarts() {
    let dir = unique_dir("persist");

    // 1. Command bar Action::CopyUrl copies & toasts, does NOT retire hint or write marker.
    let (mut rt, _replay) = app_in(dir.clone(), (1280.0, 800.0), false, |_| {});
    rt.update(|s, tx| s.run(Action::CopyUrl, tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Link copied"));
    assert!(!rt.state.copy_hint.learned);
    assert!(!dir.join(lointain::files::COPY_HINT_LEARNED_FILE).exists());

    // 2. Right-click tab menu Copy link keeps live configured shortcut, copies & toasts, does NOT retire.
    let active = rt.state.b.current().active.unwrap();
    rt.state.open_tab_menu_at(active, lointain::tab_menu::Section::Root, [10.0, 180.0, 232.0, 34.0], format!("tab-{}", active.0), true);
    rt.frame(1.0 / 60.0);
    let l = lointain::view::look(&rt.state);
    let menu = rt.state.tab_menu.clone().unwrap();
    let entries = lointain::tab_menu::entries(&rt.state, &l, &menu);
    let copy_entry = entries.iter().find(|e| e.action == lointain::tab_menu::Action::CopyLink).expect("Copy link menu entry");
    assert_eq!(copy_entry.shortcut, "⇧⌘C");
    rt.update(|s, tx| s.run_tab_menu_action(lointain::tab_menu::Action::CopyLink, tx));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.copy_hint.learned);
    assert!(!dir.join(lointain::files::COPY_HINT_LEARNED_FILE).exists());

    // 3. Hover still shows the hint because neither menu nor command action retired it.
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.1);
    assert!(rt.state.copy_hint.is_visible());

    // 4. Real keyboard shortcut (⇧⌘C in Rune window) copies, toasts, retires, and persists marker (no URL).
    send_key(&mut rt, Key::Command('c'), Mods { cmd: true, shift: true, ..Default::default() });
    assert!(rt.state.copy_hint.learned);
    assert!(!rt.state.copy_hint.is_visible());
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Link copied"));

    // Wait briefly for background atomic marker write.
    let marker = dir.join(lointain::files::COPY_HINT_LEARNED_FILE);
    for _ in 0..40 {
        if marker.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(marker.exists(), "minimal learned marker must be persisted");
    let contents = std::fs::read_to_string(&marker).unwrap();
    assert!(!contents.contains("fieldnotes.travel"), "marker must never store any URL: {contents:?}");

    // 5. Simulated restart: new State::with in the same dir starts learned and suppresses automatic hint.
    let (mut rt2, _) = app_in(dir.clone(), (1280.0, 800.0), false, |_| {});
    assert!(rt2.state.copy_hint.learned);
    hover_key(&mut rt2, DOMAIN_KEY);
    advance(&mut rt2, DELAY_SECS + 0.2);
    assert!(!rt2.state.copy_hint.is_visible());
    assert!(info_of(&rt2, TOOLTIP_KEY).is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cef_focused_shortcut_retires_hint_and_private_mode_never_persists() {
    let dir = unique_dir("cef-private");

    // 1. In Private browsing, CEF-focused Event::Shortcut("page.copy_url") retires for that private
    //    session only, writes NO persistent marker, does NOT leak to normal spaces, and resets on EndPrivate.
    let (mut rt, replay) = app_in(dir.clone(), (1280.0, 800.0), false, |s| {
        s.b.open_private("Private");
        let psp = s.b.active_space;
        let pt = s.b.new_tab(psp, "https://private.example/secret").unwrap();
        s.b.tab_mut(pt).unwrap().title = "Secret".into();
        s.b.tab_mut(pt).unwrap().loading = false;
        s.b.select_tab(pt).unwrap();
        s.secure.insert(pt, true);
    });

    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.1);
    assert!(rt.state.copy_hint.is_visible(), "hint shows in Private Night before learning");

    replay.borrow_mut().deliver(Event::Shortcut("page.copy_url".into()));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.copy_hint.is_visible());
    assert!(rt.state.copy_hint.learned_private);
    assert!(!rt.state.copy_hint.learned);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Link copied"));

    // Give any hypothetical background writer a chance — nothing must be written.
    std::thread::sleep(std::time::Duration::from_millis(40));
    assert!(!dir.join(lointain::files::COPY_HINT_LEARNED_FILE).exists(), "private use must never write persistent state");

    // Ending private clears learned_private; normal space still shows hint.
    rt.state.end_private();
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.copy_hint.learned_private);
    assert!(!rt.state.copy_hint.learned);

    // 2. Now in normal mode, CEF-focused Event::Shortcut("page.copy_url") retires and persists.
    replay.borrow_mut().deliver(Event::Shortcut("page.copy_url".into()));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.copy_hint.learned);
    let marker = dir.join(lointain::files::COPY_HINT_LEARNED_FILE);
    for _ in 0..40 {
        if marker.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(marker.exists(), "normal CEF shortcut must persist learned marker");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn keyboard_focus_reduced_motion_layouts_and_zero_idle_work() {
    // 1. Keyboard focus on address-domain triggers hint after 650ms; reduced motion renders cleanly.
    let (mut rt, replay) = app_in(PathBuf::from("/nonexistent"), (720.0, 480.0), true, |_| {});
    rt.update(|s, tx| copy_hint::on_focus(s, true, tx));
    advance(&mut rt, DELAY_SECS + 0.1);
    assert!(rt.state.copy_hint.is_visible());
    let tip = rect_of(&rt, TOOLTIP_KEY).expect("tooltip in compact 720x480");
    assert!(tip[0] >= 0.0 && tip[0] + tip[2] <= 252.0, "tooltip stays inside left sidebar on compact window: {tip:?}");

    // Resting visible tooltip does zero idle redraws or engine/host calls.
    let (sent0, host0) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let red0 = redraws();
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(redraws() - red0, 0, "resting visible tooltip must ask for 0 redraws");
    assert_eq!(replay.borrow().sent.len(), sent0);
    assert_eq!(replay.borrow().host.len(), host0);

    // Focus blur dismisses immediately; resting idle does zero redraws.
    rt.update(|s, tx| copy_hint::on_focus(s, false, tx));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.copy_hint.is_visible());
    let red1 = redraws();
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(redraws() - red1, 0, "idle browser after dismissal must ask for 0 redraws");

    // 2. Right sidebar & peeking sidebar keep tooltip strictly within sidebar bounds.
    let (rt_right, _) = app_in(PathBuf::from("/nonexistent"), (1280.0, 800.0), false, |s| {
        s.config.sidebar.side = "right".into();
        let t = s.b.active_tab().unwrap();
        s.copy_hint.show_for_scene(t.id, t.url.clone());
    });
    let rtip = rect_of(&rt_right, TOOLTIP_KEY).expect("tooltip in right sidebar");
    assert!(rtip[0] >= 1280.0 - 252.0 && rtip[0] + rtip[2] <= 1280.0, "right sidebar tooltip inside sidebar: {rtip:?}");

    let (rt_peek, _) = app_in(PathBuf::from("/nonexistent"), (1280.0, 800.0), false, |s| {
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.peek.show_sticky();
        let t = s.b.active_tab().unwrap();
        s.copy_hint.show_for_scene(t.id, t.url.clone());
    });
    assert!(rect_of(&rt_peek, TOOLTIP_KEY).is_some(), "tooltip renders inside peeking sidebar");
}

#[test]
fn adaptive_inline_and_above_address_placement_without_overlap_or_layout_shift() {
    // 1. Short domain (figma.com): shows Copy + keycaps inline at trailing edge without shifting text,
    //    and clicking the domain still opens BarMode::Edit.
    let (mut rt, _) = app(|s| {
        let active = s.b.current().active.unwrap();
        s.b.tab_mut(active).unwrap().url = "https://www.figma.com/files".into();
        s.b.tab_mut(active).unwrap().title = "Figma".into();
    });
    let text_before = rect_of(&rt, copy_hint::DOMAIN_TEXT_KEY).expect("domain text before hover");
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.1);
    assert!(rt.state.copy_hint.is_visible());
    let addr = rect_of(&rt, "address").expect("address pill");
    let dom = rect_of(&rt, DOMAIN_KEY).expect("domain hit");
    let text_after = rect_of(&rt, copy_hint::DOMAIN_TEXT_KEY).expect("domain text while hint visible");
    let tip = rect_of(&rt, TOOLTIP_KEY).expect("inline copy hint");
    assert_eq!(tooltip_texts(&rt), vec!["Copy", "⇧", "⌘", "C"]);
    assert!(
        (text_before[0] - text_after[0]).abs() < 0.5 && (text_before[2] - text_after[2]).abs() < 0.5,
        "inline hint must not shift domain text: before={text_before:?} after={text_after:?}"
    );
    assert!(
        tip[0] >= text_after[0] + text_after[2] - 0.5 && tip[0] + tip[2] <= dom[0] + dom[2] + 0.5,
        "inline hint {tip:?} must sit at trailing edge after text {text_after:?} inside domain {dom:?}"
    );
    assert!(
        tip[1] >= addr[1] - 0.5 && tip[1] + tip[3] <= addr[1] + addr[3] + 0.5,
        "inline hint {tip:?} must stay vertically inside address pill {addr:?}"
    );
    // Click-to-edit still works while inline hint is visible.
    rt.pointer_down(dom[0] + dom[2] * 0.5, dom[1] + dom[3] * 0.5);
    rt.pointer_up(dom[0] + dom[2] * 0.5, dom[1] + dom[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.bar.open, "clicking domain with inline hint must still open BarMode::Edit");

    // 2. Long domain (fieldnotes.travel in Air; bankofexample.com in Private Night):
    //    shows labeled "Copy link" above address so Space name & Private banner stay visible.
    for (label, private, url) in [
        ("air-long", false, "https://fieldnotes.travel/italy/the-dolomites"),
        ("private-long", true, "https://www.bankofexample.com/login"),
    ] {
        let (mut rt, _) = app(|s| {
            if private {
                s.b.open_private("Private");
                let psp = s.b.active_space;
                let pt = s.b.new_tab(psp, url).unwrap();
                s.b.tab_mut(pt).unwrap().title = "Bank".into();
                s.b.tab_mut(pt).unwrap().loading = false;
                s.b.select_tab(pt).unwrap();
                s.secure.insert(pt, true);
            } else {
                let active = s.b.current().active.unwrap();
                s.b.tab_mut(active).unwrap().url = url.into();
            }
        });
        hover_key(&mut rt, DOMAIN_KEY);
        advance(&mut rt, DELAY_SECS + 0.1);
        let addr = rect_of(&rt, "address").expect("address pill");
        let space = rect_of(&rt, "space-title").expect("space title / private banner");
        let tip = rect_of(&rt, TOOLTIP_KEY).expect("above-address copy hint");
        assert_eq!(tooltip_texts(&rt), vec!["Copy link", "⇧", "⌘", "C"], "{label}");
        assert!(
            tip[1] + tip[3] <= addr[1] + 0.5,
            "{label}: fallback hint {tip:?} must sit above address {addr:?}"
        );
        assert!(
            tip[1] + tip[3] < space[1],
            "{label}: fallback hint {tip:?} must keep space/private header {space:?} uncovered"
        );
    }

    // 3. Short domain with 125% zoom badge falls back above address with zero overlap against zoom-badge.
    let (mut rt, _) = app(|s| {
        let active = s.b.current().active.unwrap();
        s.b.tab_mut(active).unwrap().url = "https://www.figma.com/files".into();
        s.zoom.insert(active, lointain::zoom::ZoomLevel { percent: 125, can_in: true, can_out: true });
    });
    hover_key(&mut rt, DOMAIN_KEY);
    advance(&mut rt, DELAY_SECS + 0.1);
    let addr = rect_of(&rt, "address").expect("address pill");
    let zb = rect_of(&rt, "zoom-badge").expect("zoom badge");
    let tip = rect_of(&rt, TOOLTIP_KEY).expect("zoom fallback copy hint");
    assert!(
        tip[1] + tip[3] <= addr[1] + 0.5,
        "short domain + zoom badge must fall back above address: tip={tip:?} addr={addr:?} zoom={zb:?}"
    );
}
