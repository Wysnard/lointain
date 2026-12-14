//! Integration tests for native tab audio controls, speaker button stability, hover-preview
//! non-interference, right-click exact target menu, site-mute isolation, and engine seam events.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::{Browser, Side, TabId};
use lointain_engine::seam::{Replay, World};
use lointain_engine::{Command, Event};
use rune::{App, Env, Runtime};

fn audio_app() -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(vec![]);
    replay.borrow_mut().world = World::default();
    let mut b = Browser::new("Personal");
    let sp = b.active_space;
    let tabs = [
        ("https://www.nts.live/", "NTS Radio"),
        ("https://studio.example.com/session", "Studio session"),
        ("https://en.wikipedia.org/wiki/Horizon", "Horizon — Wikipedia"),
        ("https://soundcloud.com/discover", "SoundCloud"),
        ("https://notes.example.com/field", "Field notes"),
    ];
    for (u, t) in tabs {
        let id = b.new_tab(sp, u).unwrap();
        let tab = b.tab_mut(id).unwrap();
        tab.title = t.into();
        tab.loading = false;
    }
    let active = b.current().tabs[2];
    b.select_tab(active).unwrap();
    let mut s = State::with(
        PathBuf::from("/nonexistent"),
        Config::default(),
        Theme::default_theme(),
        b,
        vec![],
        Default::default(),
        engine,
    );
    s.engine_live = true;
    s.bar_inline = true;
    for &id in &s.b.current().tabs.clone() {
        s.created.insert(id);
    }
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 1024.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    (rt, replay)
}

fn rect_of(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .map(|e| e.rect)
}

fn info_of(rt: &Runtime<State>, key: &str) -> Option<rune::ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("expected element {key:?}"));
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(0.25);
}

fn right_click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("expected element {key:?}"));
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(0.25);
}

#[test]
fn background_tab_speaker_mutes_without_selecting_or_dragging_and_stays_stable_on_hover() {
    let (mut rt, replay) = audio_app();
    let nts = rt.state.b.current().tabs[0];
    let active = rt.state.b.current().active.unwrap();
    let silent = rt.state.b.current().tabs[4];
    assert_ne!(nts, active);

    // Silent unmuted tab has no speaker button at all.
    assert!(rect_of(&rt, &format!("tab-audio-{}", silent.0)).is_none());

    // Deliver real Event::Audio from engine seam.
    replay.borrow_mut().deliver(Event::Audio { tab: nts.0, playing: true });
    rt.frame(1.0 / 60.0);

    let key = format!("tab-audio-{}", nts.0);
    let rest_rect = rect_of(&rt, &key).expect("playing tab shows speaker button");
    let info = info_of(&rt, &key).expect("speaker button info");
    assert_eq!(info.label.as_deref(), Some("Mute tab"));

    // Hover the row (far left of title): close button appears, speaker X must NOT shift!
    let row_rect = rect_of(&rt, &format!("tab-{}", nts.0)).expect("tab row rect");
    rt.pointer_move(row_rect[0] + 50.0, row_rect[1] + row_rect[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert!(rect_of(&rt, &format!("tab-close-{}", nts.0)).is_some(), "close button appears on hover");
    let hover_rect = rect_of(&rt, &key).expect("speaker button on hover");
    assert!(
        (rest_rect[0] - hover_rect[0]).abs() < 0.5,
        "speaker X must stay stable on hover: rest={:.1}, hover={:.1}",
        rest_rect[0],
        hover_rect[0]
    );

    // Hovering speaker button suppresses hover preview even past the cold delay.
    let (sx, sy) = (hover_rect[0] + hover_rect[2] * 0.5, hover_rect[1] + hover_rect[3] * 0.5);
    rt.pointer_move(sx, sy);
    for _ in 0..35 {
        rt.frame(1.0 / 60.0);
    }
    assert!(!rt.state.hover_preview.is_visible(), "hover preview must not open while hovering speaker");

    // Dragging on the speaker button must not start a tab drag.
    rt.pointer_down(sx, sy);
    rt.pointer_move(sx + 20.0, sy + 20.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drag.is_none(), "dragging from speaker must not drag the tab");
    rt.pointer_up(sx + 20.0, sy + 20.0);
    rt.frame(1.0 / 60.0);

    // Clicking speaker button mutes `nts` without changing the active tab.
    click_key(&mut rt, &key);
    assert_eq!(rt.state.b.current().active, Some(active), "muting background tab must not switch pages");
    assert!(rt.state.audio.effective_muted(&rt.state, nts));
    assert!(
        replay.borrow().sent.contains(&Command::SetAudioMuted { tab: nts.0, muted: true }),
        "must send Command::SetAudioMuted(true)"
    );
    let muted_info = info_of(&rt, &key).expect("muted speaker button remains visible");
    assert_eq!(muted_info.label.as_deref(), Some("Unmute tab"));

    // Clicking again unmutes without selecting.
    click_key(&mut rt, &key);
    assert_eq!(rt.state.b.current().active, Some(active));
    assert!(!rt.state.audio.effective_muted(&rt.state, nts));
    assert!(
        replay.borrow().sent.contains(&Command::SetAudioMuted { tab: nts.0, muted: false }),
        "must send Command::SetAudioMuted(false)"
    );
}

#[test]
fn pins_and_split_halves_use_favicon_slot_and_preserve_close() {
    let (mut rt, replay) = audio_app();
    let pin_id = rt.state.b.current().tabs[0];
    let split_a = rt.state.b.current().tabs[1];
    let split_b = rt.state.b.current().tabs[3];
    let active = rt.state.b.current().active.unwrap();
    rt.state.b.pin(pin_id).unwrap();
    rt.state.b.split(split_a, split_b, Side::Right).unwrap();
    rt.state.b.select_tab(active).unwrap();
    replay.borrow_mut().deliver(Event::Audio { tab: pin_id.0, playing: true });
    replay.borrow_mut().deliver(Event::Audio { tab: split_a.0, playing: true });
    rt.frame(1.0 / 60.0);

    // Pin shows speaker in favicon slot and preserves close on hover.
    let pin_audio = format!("pin-audio-{}", pin_id.0);
    assert!(rect_of(&rt, &pin_audio).is_some(), "playing pin shows speaker in favicon slot");
    click_key(&mut rt, &pin_audio);
    assert_eq!(rt.state.b.current().active, Some(active), "pin speaker click must not select pin");
    assert!(rt.state.audio.effective_muted(&rt.state, pin_id));

    // Hover pin: close button is still present.
    let pin_rect = rect_of(&rt, &format!("pin-{}", pin_id.0)).unwrap();
    rt.pointer_move(pin_rect[0] + 6.0, pin_rect[1] + 6.0);
    rt.frame(1.0 / 60.0);
    assert!(rect_of(&rt, &format!("pin-close-{}", pin_id.0)).is_some(), "pin close button preserved");

    // Split half shows speaker in favicon slot and preserves close on hover.
    let half_audio = format!("tab-audio-{}", split_a.0);
    assert!(rect_of(&rt, &half_audio).is_some(), "playing split half shows speaker in favicon slot");
    click_key(&mut rt, &half_audio);
    assert_eq!(rt.state.b.current().active, Some(active), "split half speaker click must not select tab");
    assert!(rt.state.audio.effective_muted(&rt.state, split_a));
    let half_rect = rect_of(&rt, &format!("tab-{}", split_a.0)).unwrap();
    rt.pointer_move(half_rect[0] + half_rect[2] * 0.5, half_rect[1] + half_rect[3] * 0.5);
    rt.frame(1.0 / 60.0);
    assert!(rect_of(&rt, &format!("tab-close-{}", split_a.0)).is_some(), "split half close button preserved");
}

#[test]
fn right_click_menu_site_mute_and_unmute_clarity_and_mute_other_tabs() {
    let (mut rt, replay) = audio_app();
    let nts = rt.state.b.current().tabs[0];
    let studio = rt.state.b.current().tabs[1];
    let active = rt.state.b.current().active.unwrap();
    let sc = rt.state.b.current().tabs[3];

    replay.borrow_mut().deliver(Event::Audio { tab: nts.0, playing: true });
    replay.borrow_mut().deliver(Event::Audio { tab: sc.0, playing: true });
    rt.frame(1.0 / 60.0);

    // Right-click exact target `studio` (background tab).
    right_click_key(&mut rt, &format!("tab-{}", studio.0));

    let l = lointain::view::look(&rt.state);
    let m = rt.state.tab_menu.clone().unwrap();
    let items = lointain::tab_menu::entries(&rt.state, &l, &m);
    assert!(items.iter().any(|e| e.label == "Mute tab" && e.enabled));
    assert!(items.iter().any(|e| e.label == "More audio options" && e.submenu && e.enabled));

    // Open "More audio options" submenu and click "Mute site".
    let more_idx = items.iter().position(|e| e.label == "More audio options").unwrap();
    click_key(&mut rt, &format!("tab-menu-item-{more_idx}"));
    let m_sub = rt.state.tab_menu.clone().unwrap();
    assert_eq!(m_sub.section, lointain::tab_menu::Section::MoreAudio);
    let sub_items = lointain::tab_menu::entries(&rt.state, &l, &m_sub);
    assert!(sub_items.iter().any(|e| e.label == "Mute site" && e.enabled));
    assert!(sub_items.iter().any(|e| e.label == "Mute other tabs" && e.enabled));

    let mute_site_idx = sub_items.iter().position(|e| e.label == "Mute site").unwrap();
    click_key(&mut rt, &format!("tab-menu-item-{mute_site_idx}"));
    assert_eq!(rt.state.b.current().active, Some(active), "menu action must not switch active tab");
    assert!(rt.state.audio.is_site_muted(&rt.state, studio));
    assert!(rt.state.audio.effective_muted(&rt.state, studio));

    // Reopen menu on `studio`: effective site mute is clear ("Unmute tab" + "By site", "Unmute site" in More audio options).
    right_click_key(&mut rt, &format!("tab-{}", studio.0));
    let m2 = rt.state.tab_menu.clone().unwrap();
    let items2 = lointain::tab_menu::entries(&rt.state, &l, &m2);
    let unmute_tab_item = items2.iter().find(|e| e.label == "Unmute tab").expect("Unmute tab item");
    assert_eq!(unmute_tab_item.shortcut, "By site", "must make effective site mute clear");

    let more_idx2 = items2.iter().position(|e| e.label == "More audio options").unwrap();
    click_key(&mut rt, &format!("tab-menu-item-{more_idx2}"));
    let m2_sub = rt.state.tab_menu.clone().unwrap();
    let sub_items2 = lointain::tab_menu::entries(&rt.state, &l, &m2_sub);
    assert!(sub_items2.iter().any(|e| e.label == "Unmute site" && e.enabled));

    // Return to root and click "Unmute tab" on a site-muted tab: MUST actually unmute it (never do nothing!).
    click_key(&mut rt, "tab-menu-item-0"); // Back to root
    let unmute_idx = items2.iter().position(|e| e.label == "Unmute tab").unwrap();
    click_key(&mut rt, &format!("tab-menu-item-{unmute_idx}"));
    assert!(!rt.state.audio.effective_muted(&rt.state, studio), "Unmute tab must take effect even when site is muted");

    // Reopen menu on `nts`, open "More audio options" and click "Mute other tabs": mutes `sc`, leaves `nts` audible.
    right_click_key(&mut rt, &format!("tab-{}", nts.0));
    let m3 = rt.state.tab_menu.clone().unwrap();
    let items3 = lointain::tab_menu::entries(&rt.state, &l, &m3);
    let more_idx3 = items3.iter().position(|e| e.label == "More audio options").unwrap();
    click_key(&mut rt, &format!("tab-menu-item-{more_idx3}"));
    let m3_sub = rt.state.tab_menu.clone().unwrap();
    let sub_items3 = lointain::tab_menu::entries(&rt.state, &l, &m3_sub);
    let others_idx = sub_items3.iter().position(|e| e.label == "Mute other tabs").unwrap();
    click_key(&mut rt, &format!("tab-menu-item-{others_idx}"));
    assert!(!rt.state.audio.effective_muted(&rt.state, nts));
    assert!(rt.state.audio.effective_muted(&rt.state, sc));
}

#[test]
fn duplicate_audio_events_cost_no_redraws_and_navigation_updates_site_mute() {
    let (mut rt, replay) = audio_app();
    let tab: TabId = rt.state.b.current().tabs[0];

    // First playing=true event triggers redraw.
    replay.borrow_mut().deliver(Event::Audio { tab: tab.0, playing: true });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.audio.is_playing(tab));

    // Duplicate playing=true event must cost zero redraws.
    let before = lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
    replay.borrow_mut().deliver(Event::Audio { tab: tab.0, playing: true });
    rt.frame(1.0 / 60.0);
    let after = lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
    assert_eq!(after - before, 0, "duplicate Event::Audio must cost zero redraws");

    // Mute site `muted.example.com`, then navigate `tab` onto `muted.example.com`: auto-mutes!
    rt.state.audio.seed_site_muted("muted.example.com", false);
    replay.borrow_mut().deliver(Event::Url(tab.0, "https://muted.example.com/track".into()));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.audio.is_playing(tab), "cross-host navigation clears stale playing state");
    assert!(rt.state.audio.effective_muted(&rt.state, tab));
    assert!(replay.borrow().sent.contains(&Command::SetAudioMuted { tab: tab.0, muted: true }));
}
