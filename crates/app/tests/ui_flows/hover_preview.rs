//! Headless integration and regression tests for Snapshot 02 sidebar tab hover preview:
//! - 380ms cold hover delay and ~75ms warm rapid-switch delay on eligible non-active tabs
//! - Right-click BEFORE and AFTER preview appears: immediate cancel + full `tab_menu` without activating
//! - Suppression while `tab_menu` (root or submenu) or any overlay/drag/collapse is active
//! - No rebound on Escape (from `tab_menu` or visible preview) until fresh hover
//! - Real cached thumbnail capture via existing `Command::Cdp` (`Page.captureScreenshot`) seam:
//!   bounded memory-only LRU, non-blocking off-thread decode, navigation invalidation, stale async
//!   rejection, no waking closed/lazy/dormant tabs, strict privacy isolation & lifecycle cleanup
//! - Split pairs show both panes; right-click targets exact split half
//! - Direct `×` / `−`, shortcuts, reduced motion, both sidebar sides, compact clamping, and idle 0-work

use std::cell::RefCell;
use std::rc::Rc;

use lointain::hover_preview::{DELAY_COLD_SECS, DELAY_WARM_SECS, PreviewTarget};
use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::{Browser, Side, TabId};
use lointain_engine::seam::{Replay, Step, World};
use lointain_engine::{Command, Event};
use rune::{App, Env, Key, Mods, Runtime};

use crate::common::{has_key, redraws, send_key, texts_in};

fn runtime_with(size: (f32, f32), tweak: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    replay.borrow_mut().world = World::default();
    let mut s = State::demo();
    s.engine = engine;
    s.bar_inline = true;
    tweak(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    (rt, replay)
}

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("missing element {key:?}"))
        .rect
}

fn hover_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key);
    rt.pointer_move(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.frame(1.0 / 60.0);
}

fn rclick_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key);
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key);
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 0x3F) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 0x3F) as usize] as char } else { '=' });
    }
    out
}

fn sample_png_cdp_json(r: u8, g: u8, b: u8) -> String {
    let (w, h) = (32u32, 20u32);
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        pixels.extend_from_slice(&[r, g, b, 255]);
    }
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(&pixels).unwrap();
    }
    serde_json::json!({ "data": encode_base64(&png_bytes) }).to_string()
}

fn wait_for_thumb_cached(rt: &mut Runtime<State>, tab: TabId, url: &str) -> bool {
    for _ in 0..80 {
        let nav_gen = rt.state.hover_preview.nav_gen(tab);
        if rt.state.hover_preview.cache.peek(tab, url, nav_gen).is_some() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        rt.frame(1.0 / 60.0);
    }
    false
}

#[test]
fn cold_380ms_and_warm_75ms_hover_delays_and_active_tab_excluded() {
    let (mut rt, _replay) = runtime_with((1280.0, 1024.0), |_| {});
    let active = rt.state.b.current().active.unwrap();
    let tabs: Vec<TabId> = rt.state.b.current().tabs.clone();
    let t1 = tabs.iter().copied().find(|&id| id != active).unwrap();
    let t2 = tabs.iter().copied().find(|&id| id != active && id != t1).unwrap();

    // Hovering the active tab never arms or shows a preview.
    hover_key(&mut rt, &format!("tab-{}", active.0));
    rt.frame(0.5);
    assert!(!rt.state.hover_preview.is_active());
    assert!(!has_key(&rt, "hover-preview"));

    // Hovering inactive tab t1 arms pending, stays hidden before 380ms, shows at 380ms.
    hover_key(&mut rt, &format!("tab-{}", t1.0));
    assert!(rt.state.hover_preview.is_pending());
    rt.frame(0.200);
    assert!(!rt.state.hover_preview.is_visible(), "must not appear at 200ms (< 380ms)");
    assert!(!has_key(&rt, "hover-preview"));
    rt.frame(0.160);
    assert!(!rt.state.hover_preview.is_visible(), "must not appear at 360ms (< 380ms)");
    rt.frame(0.030);
    assert!(rt.state.hover_preview.is_visible(), "must appear once 380ms elapsed");
    assert_eq!(rt.state.hover_preview.visible_target(), Some(PreviewTarget::Tab(t1)));
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "hover-preview"));

    // Moving rapidly to another eligible tab t2 uses the ~75ms warm delay.
    hover_key(&mut rt, &format!("tab-{}", t2.0));
    assert!(rt.state.hover_preview.is_pending());
    rt.frame(0.040);
    assert!(!rt.state.hover_preview.is_visible(), "warm preview waits ~75ms");
    rt.frame(0.045);
    assert!(rt.state.hover_preview.is_visible(), "warm preview opens around 75ms");
    assert_eq!(rt.state.hover_preview.visible_target(), Some(PreviewTarget::Tab(t2)));

    // Leaving to blank page dismisses preview cleanly.
    rt.pointer_move(700.0, 500.0);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.hover_preview.is_visible());
    assert!(!has_key(&rt, "hover-preview"));

    // After the 320ms hot window expires, hovering t1 again requires the full 380ms cold delay.
    rt.frame(0.400);
    hover_key(&mut rt, &format!("tab-{}", t1.0));
    rt.frame(DELAY_WARM_SECS + 0.05);
    assert!(!rt.state.hover_preview.is_visible(), "cold delay must apply after hot window expires");
    rt.frame(DELAY_COLD_SECS);
    assert!(rt.state.hover_preview.is_visible());
}

#[test]
fn right_click_before_and_after_preview_cancels_opens_tab_menu_suppresses_and_never_rebounds_on_escape() {
    let (mut rt, _replay) = runtime_with((1280.0, 1024.0), |_| {});
    let active = rt.state.b.current().active.unwrap();
    let tabs: Vec<TabId> = rt.state.b.current().tabs.clone();
    let bg = tabs.iter().copied().find(|&id| id != active).unwrap();
    let bg2 = tabs.iter().copied().find(|&id| id != active && id != bg).unwrap();
    let bg_key = format!("tab-{}", bg.0);

    // 1. Right-click BEFORE preview appears (mid-380ms timer): immediately cancels timer & opens
    //    full tab_menu targeting bg WITHOUT activating bg.
    hover_key(&mut rt, &bg_key);
    rt.frame(0.150);
    assert!(rt.state.hover_preview.is_pending());
    rclick_key(&mut rt, &bg_key);
    assert!(!rt.state.hover_preview.is_active(), "right-click must immediately cancel pending timer");
    assert_eq!(rt.state.b.current().active, Some(active), "right-click must NOT activate target tab");
    assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.tab), Some(bg));
    assert!(has_key(&rt, "tab-menu"));
    assert!(!has_key(&rt, "hover-preview"));

    // Waiting > 500ms while menu (and Move to Space submenu) is open must NEVER pop hover preview.
    rt.frame(0.600);
    assert!(!rt.state.hover_preview.is_active());
    let move_idx = rt
        .elements()
        .iter()
        .find(|e| e.label.as_deref() == Some("Move to Space"))
        .and_then(|e| e.key.clone())
        .expect("Move to Space item");
    click_key(&mut rt, &move_idx);
    assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.section), Some(lointain::tab_menu::Section::MoveToSpace));
    rt.frame(0.600);
    assert!(!rt.state.hover_preview.is_active(), "submenu must keep hover preview suppressed");

    // First Escape returns from submenu to root; second Escape closes menu.
    send_key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.section), Some(lointain::tab_menu::Section::Root));
    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.tab_menu.is_none());

    // Stationary cursor after Escape MUST NOT rebound preview even after > 500ms.
    for _ in 0..40 {
        rt.frame(0.020);
    }
    assert!(!rt.state.hover_preview.is_active(), "Escape from tab_menu must NOT rebound hover preview");
    assert!(!has_key(&rt, "hover-preview"));

    // Fresh hover (leave bg -> re-enter bg) restores normal 380ms preview.
    rt.pointer_move(700.0, 500.0);
    rt.frame(1.0 / 60.0);
    hover_key(&mut rt, &bg_key);
    rt.frame(0.400);
    assert!(rt.state.hover_preview.is_visible(), "fresh hover after leaving must show preview again");
    assert_eq!(rt.state.hover_preview.visible_target(), Some(PreviewTarget::Tab(bg)));

    // 2. Right-click AFTER preview is visible: immediately cancels preview & opens full tab_menu
    //    for bg without activating bg.
    rclick_key(&mut rt, &bg_key);
    assert!(!rt.state.hover_preview.is_active(), "right-click after preview must dismiss immediately");
    assert!(!has_key(&rt, "hover-preview"));
    assert_eq!(rt.state.b.current().active, Some(active));
    assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.tab), Some(bg));
    assert!(has_key(&rt, "tab-menu"));

    // Close menu with Escape while cursor stays stationary ON bg -> must NOT rebound!
    send_key(&mut rt, Key::Escape, Mods::default());
    for _ in 0..30 {
        rt.frame(0.020);
    }
    assert!(!rt.state.hover_preview.is_active(), "stationary cursor on bg after Escape must NOT rebound");
    assert!(!has_key(&rt, "hover-preview"));
    // Leave bg and re-enter bg fresh -> preview works again.
    rt.pointer_move(700.0, 500.0);
    rt.frame(1.0 / 60.0);
    hover_key(&mut rt, &bg_key);
    rt.frame(0.400);
    assert!(rt.state.hover_preview.is_visible(), "fresh hover on bg after stationary Escape must work");
    // Move to bg2 -> warm preview opens.
    hover_key(&mut rt, &format!("tab-{}", bg2.0));
    rt.frame(0.100);
    assert!(rt.state.hover_preview.is_visible());
    assert_eq!(rt.state.hover_preview.visible_target(), Some(PreviewTarget::Tab(bg2)));

    // Direct Escape while preview is visible dismisses preview with no rebound until fresh hover.
    send_key(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.hover_preview.is_active());
    rt.frame(0.500);
    assert!(!rt.state.hover_preview.is_active(), "Escape on visible preview must not rebound");
}

#[test]
fn real_thumbnail_capture_caching_invalidation_and_stale_async_rejection() {
    let (mut rt, replay) = runtime_with((1280.0, 1024.0), |s| {
        s.engine_live = true;
    });
    let active = rt.state.b.current().active.unwrap();
    let bg = rt.state.b.current().tabs.iter().copied().find(|&id| id != active).unwrap();
    let bg_url = rt.state.b.tab(bg).unwrap().url.clone();
    // Mark bg as already created in Chromium (ordinary open tab, NOT lazy).
    rt.state.pages.attach_live(bg, rt.state.b.tab_jar(bg));

    // 1. Hovering bg for 380ms triggers exactly ONE CDP Page.captureScreenshot command.
    hover_key(&mut rt, &format!("tab-{}", bg.0));
    rt.frame(0.400);
    assert!(rt.state.hover_preview.is_visible());
    let cdp_cmds: Vec<(u64, u64)> = replay
        .borrow()
        .sent
        .iter()
        .filter_map(|c| match c {
            Command::Cdp { id, tab, method, .. } if method == "Page.captureScreenshot" => Some((*id, tab.tab().map_or(0, |t| t.0))),
            _ => None,
        })
        .collect();
    assert_eq!(cdp_cmds.len(), 1, "expected exactly 1 captureScreenshot CDP command");
    assert_eq!(cdp_cmds[0].1, bg.0);
    let cid1 = cdp_cmds[0].0;

    // Before CDP returns, card renders cleanly text-only (no hover-preview-shot).
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "hover-preview"));
    assert!(!has_key(&rt, "hover-preview-shot"), "unavailable snapshot must stay text-only");

    // Deliver real encoded PNG via Event::CdpResult -> off-thread decode -> cached & displayed.
    replay.borrow_mut().deliver(Event::CdpResult {
        id: cid1,
        tab: bg.into(),
        ok: true,
        result: sample_png_cdp_json(40, 120, 90),
    });
    rt.frame(1.0 / 60.0);
    assert!(wait_for_thumb_cached(&mut rt, bg, &bg_url), "thumbnail should decode off-thread and cache");
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "hover-preview-shot"), "cached real thumbnail must render in Snapshot 02");

    // 2. Leave and re-hover bg: uses cached thumbnail immediately with ZERO extra CDP commands!
    rt.pointer_move(700.0, 500.0);
    rt.frame(0.400);
    let sent_before = replay.borrow().sent.len();
    hover_key(&mut rt, &format!("tab-{}", bg.0));
    rt.frame(0.400);
    assert!(rt.state.hover_preview.is_visible());
    assert_eq!(replay.borrow().sent.len(), sent_before, "cached thumbnail must not trigger another CDP capture");
    assert!(has_key(&rt, "hover-preview-shot"));

    // 3. Navigation invalidation: Event::Url bumps nav_gen and drops old cached thumbnail!
    let new_url = "https://github.com/anomalyco/rune/releases".to_string();
    replay.borrow_mut().deliver(Event::Url(bg.into(), new_url.clone()));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.hover_preview.cache.is_empty(), "navigation must invalidate cached thumbnail");
    assert!(!has_key(&rt, "hover-preview-shot"), "invalidated thumbnail must not stay on screen");

    // 4. Stale async test: trigger a new capture for new_url, then navigate again BEFORE CdpResult arrives.
    rt.pointer_move(700.0, 500.0);
    rt.frame(0.400);
    hover_key(&mut rt, &format!("tab-{}", bg.0));
    rt.frame(0.400);
    let cid2 = replay
        .borrow()
        .sent
        .iter()
        .rev()
        .find_map(|c| match c {
            Command::Cdp { id, method, .. } if method == "Page.captureScreenshot" => Some(*id),
            _ => None,
        })
        .expect("second capture requested after invalidation");
    assert_ne!(cid1, cid2);

    // Navigate to third URL while cid2 is still in flight.
    let third_url = "https://github.com/anomalyco/rune/issues".to_string();
    replay.borrow_mut().deliver(Event::Url(bg.into(), third_url.clone()));
    rt.frame(1.0 / 60.0);

    // Late CdpResult for cid2 arrives -> MUST be rejected and NEVER cached!
    replay.borrow_mut().deliver(Event::CdpResult {
        id: cid2,
        tab: bg.into(),
        ok: true,
        result: sample_png_cdp_json(200, 30, 30),
    });
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.hover_preview.cache.is_empty(), "stale async CdpResult must be dropped");
    assert!(!has_key(&rt, "hover-preview-shot"));

    // Closing bg drops all state and never crashes on a late event.
    rt.update(|s, _| s.close(bg));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.hover_preview.is_visible());
}

#[test]
fn never_wakes_closed_kept_lazy_dormant_native_or_private_tabs() {
    let (mut rt, replay) = runtime_with((1280.0, 1024.0), |s| {
        s.engine_live = true;
        let sp = s.b.active_space;
        // Closed kept link (`open == false`).
        let kept = s.b.new_tab(sp, "https://forestis.it/rooms").unwrap();
        s.b.tab_mut(kept).unwrap().title = "Forestis — Rooms".into();
        s.b.tab_mut(kept).unwrap().loading = false;
        s.b.keep_tab(kept).unwrap();
        s.b.close_page(kept).unwrap();
        // Lazy/dormant open ordinary tab (NOT live in `s.pages`).
        let lazy = s.b.new_tab(sp, "https://fieldwork.press/alps").unwrap();
        s.b.tab_mut(lazy).unwrap().title = "Fieldwork — Alps".into();
        s.b.tab_mut(lazy).unwrap().loading = false;
    });
    let sp = rt.state.b.current();
    let active = sp.active.unwrap();
    let kept = sp.kept[0];
    let lazy = sp.tabs.iter().copied().find(|&id| id != active && !rt.state.pages.is_live(id)).unwrap();
    assert!(!rt.state.b.tab(kept).unwrap().open);
    assert!(!rt.state.pages.is_live(kept));
    assert!(!rt.state.pages.is_live(lazy));

    let sent0 = replay.borrow().sent.len();

    // Hover closed kept link -> shows text-only card with subtle bookmark + "Kept · Closed" cue
    // and clean domain subtitle, ZERO engine commands!
    hover_key(&mut rt, &format!("tab-{}", kept.0));
    rt.frame(0.400);
    assert!(rt.state.hover_preview.is_visible());
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "hover-preview"));
    assert!(!has_key(&rt, "hover-preview-shot"), "closed kept link must be text-only");
    assert!(has_key(&rt, "hover-preview-kept-cue-0"), "closed kept link must show kept cue");
    assert!(has_key(&rt, "hover-preview-kept-icon-0"), "closed kept link must show subtle bookmark icon");
    let card_texts = texts_in(&rt, "hover-preview");
    assert!(
        card_texts.iter().any(|t| t == "Kept · Closed"),
        "closed kept link must show 'Kept · Closed' cue, got {card_texts:?}"
    );
    assert!(
        card_texts.iter().any(|t| t == "forestis.it"),
        "closed kept link domain must stay clean without '· Kept link', got {card_texts:?}"
    );
    assert_eq!(replay.borrow().sent.len(), sent0, "hovering closed kept link must not wake or send commands");
    assert!(!rt.state.b.tab(kept).unwrap().open);

    // Hover lazy uncreated tab -> shows text-only card, ZERO CreateTab / ZERO Cdp commands!
    hover_key(&mut rt, &format!("tab-{}", lazy.0));
    rt.frame(0.100);
    assert!(rt.state.hover_preview.is_visible());
    rt.frame(1.0 / 60.0);
    assert!(!has_key(&rt, "hover-preview-shot"), "lazy tab must stay text-only without waking");
    assert_eq!(replay.borrow().sent.len(), sent0, "hovering lazy tab must send ZERO engine commands");
    assert!(!rt.state.pages.is_live(lazy), "hovering lazy tab must NOT create CEF tab");

    // Private browsing: even an open created private tab NEVER sends captureScreenshot and stays text-only!
    rt.update(|s, _| {
        let (p, _) = s.b.open_private("Private");
        let a = s.b.new_tab(p, "https://mail.proton.me/").unwrap();
        s.b.tab_mut(a).unwrap().title = "Proton Mail".into();
        s.b.tab_mut(a).unwrap().loading = false;
        let b = s.b.new_tab(p, "https://bank.example/vault").unwrap();
        s.b.tab_mut(b).unwrap().title = "Vault — Private Bank".into();
        s.b.tab_mut(b).unwrap().loading = false;
        s.pages.attach_live(a, s.b.tab_jar(a));
        s.pages.attach_live(b, s.b.tab_jar(b));
        let _ = s.b.select_tab(a);
    });
    rt.frame(0.5);
    let priv_bg = rt.state.b.current().tabs[1];
    let sent_priv = replay.borrow().sent.len();
    hover_key(&mut rt, &format!("tab-{}", priv_bg.0));
    rt.frame(0.450);
    assert!(rt.state.hover_preview.is_visible(), "private tab hover must show text-only preview");
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "hover-preview"));
    assert!(!has_key(&rt, "hover-preview-shot"), "Private Night preview must be text-only");
    assert!(
        replay.borrow().sent[sent_priv..]
            .iter()
            .all(|c| !matches!(c, Command::Cdp { method, .. } if method == "Page.captureScreenshot")),
        "must NEVER screenshot private tabs"
    );

    // Ending private browsing immediately clears visible preview and private tab state.
    rt.update(|s, _| s.end_private());
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.hover_preview.is_active());
    assert!(!has_key(&rt, "hover-preview"));
}

#[test]
fn split_pair_shows_both_panes_and_right_click_targets_exact_half() {
    let (mut rt, _replay) = runtime_with((1280.0, 1024.0), |s| {
        let sp = s.b.active_space;
        let a = s.b.new_tab(sp, "https://sbb.ch/timetable").unwrap();
        s.b.tab_mut(a).unwrap().title = "Train timetable".into();
        s.b.tab_mut(a).unwrap().loading = false;
        let b = s.b.new_tab(sp, "https://notion.so/trip-notes").unwrap();
        s.b.tab_mut(b).unwrap().title = "Trip notes".into();
        s.b.tab_mut(b).unwrap().loading = false;
        let active = s.b.current().tabs[0];
        s.b.split(a, b, Side::Right).unwrap();
        s.b.select_tab(active).unwrap();
        // Seed real RGBA thumbnails for both panes in this test.
        let px_a = rune::Pixels::from_rgba(16, 10, vec![90; 16 * 10 * 4]);
        let px_b = rune::Pixels::from_rgba(16, 10, vec![160; 16 * 10 * 4]);
        s.hover_preview.seed_thumbnail(a, "https://sbb.ch/timetable", px_a, 16 * 10 * 4);
        s.hover_preview.seed_thumbnail(b, "https://notion.so/trip-notes", px_b, 16 * 10 * 4);
    });
    let active = rt.state.b.current().active.unwrap();
    let split = rt.state.b.current().splits[0];
    let (a, b) = (split.a, split.b);

    // Hovering half A shows BOTH panes with each caption paired directly beneath its own preview.
    hover_key(&mut rt, &format!("tab-{}", a.0));
    rt.frame(0.400);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.hover_preview.visible_target(), Some(PreviewTarget::Split(split)));
    assert!(has_key(&rt, "hover-preview-info-0"));
    assert!(has_key(&rt, "hover-preview-info-1"));
    assert!(has_key(&rt, "hover-preview-shot-0"));
    assert!(has_key(&rt, "hover-preview-shot-1"));
    let shot0 = rect_of(&rt, "hover-preview-shot-0");
    let shot1 = rect_of(&rt, "hover-preview-shot-1");
    let info0 = rect_of(&rt, "hover-preview-info-0");
    let info1 = rect_of(&rt, "hover-preview-info-1");
    assert!(info0[1] >= shot0[1] + shot0[3] - 0.5, "caption 0 must sit directly beneath shot 0");
    assert!(info1[1] >= shot1[1] + shot1[3] - 0.5, "caption 1 must sit directly beneath shot 1");
    assert!((info0[0] - shot0[0]).abs() < 1.0, "caption 0 must align with shot 0 horizontally");
    assert!((info1[0] - shot1[0]).abs() < 1.0, "caption 1 must align with shot 1 horizontally");
    assert!(shot0[0] + shot0[2] < shot1[0], "pane 0 must sit to the left of pane 1");
    assert!((info0[1] - info1[1]).abs() < 1.0, "both split captions must align horizontally");
    let card_texts = texts_in(&rt, "hover-preview");
    assert!(card_texts.iter().any(|t| t == "Train timetable"));
    assert!(card_texts.iter().any(|t| t == "Trip notes"));

    // Right-clicking half B cancels preview and opens tab_menu specifically for B without activating!
    rclick_key(&mut rt, &format!("tab-{}", b.0));
    assert!(!rt.state.hover_preview.is_active());
    assert_eq!(rt.state.tab_menu.as_ref().map(|m| m.tab), Some(b));
    assert_eq!(rt.state.b.current().active, Some(active));

    // Selecting the split makes both panes active on screen -> hovering either half shows NO preview.
    send_key(&mut rt, Key::Escape, Mods::default());
    rt.update(|s, _| s.select(a));
    rt.frame(1.0 / 60.0);
    hover_key(&mut rt, &format!("tab-{}", b.0));
    rt.frame(0.500);
    assert!(!rt.state.hover_preview.is_active(), "active split must not show hover preview");
}

#[test]
fn preserves_direct_close_overlays_sidebar_collapse_right_side_clamping_and_idle_zero_work() {
    let (mut rt, replay) = runtime_with((720.0, 480.0), |s| {
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
    });
    let active = rt.state.b.current().active.unwrap();
    let bg = rt.state.b.current().tabs.iter().copied().find(|&id| id != active).unwrap();

    // Hover inactive tab on right-side sidebar in compact 720×480 window -> clamped inside bounds.
    hover_key(&mut rt, &format!("tab-{}", bg.0));
    rt.frame(0.400);
    rt.frame(1.0 / 60.0);
    let card = rect_of(&rt, "hover-preview");
    assert!(card[0] >= 8.5, "right-sidebar card left {} clipped", card[0]);
    assert!(card[0] + card[2] <= 720.0 - 252.0 - 5.0, "card must sit left of right sidebar");
    assert!(card[1] >= 8.5 && card[1] + card[3] <= 480.0 - 9.5, "card vertically clamped in 720×480");

    // Idle while preview is visible: ZERO redraws, ZERO commands, ZERO host calls!
    let (sent0, host0) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let red0 = redraws();
    for _ in 0..60 {
        rt.frame(1.0 / 120.0);
    }
    assert_eq!(redraws() - red0, 0, "visible hover preview must not redraw while idle");
    assert_eq!(replay.borrow().sent.len(), sent0);
    assert_eq!(replay.borrow().host.len(), host0);

    // Direct × button on hovered tab still works and dismisses preview without activating bg.
    assert!(has_key(&rt, &format!("tab-close-{}", bg.0)));
    click_key(&mut rt, &format!("tab-close-{}", bg.0));
    assert!(rt.state.b.tab(bg).is_none());
    assert_eq!(rt.state.b.current().active, Some(active));
    assert!(!rt.state.hover_preview.is_active());
    // Settle row spring layout after closing bg and move off before hovering bg2.
    rt.pointer_move(100.0, 200.0);
    rt.frame(0.5);

    // Opening command bar (⌘T) or collapsing sidebar (⌘S) suppresses hover preview.
    let bg2 = rt.state.b.current().tabs.iter().copied().find(|&id| id != active).unwrap();
    hover_key(&mut rt, &format!("tab-{}", bg2.0));
    rt.frame(0.400);
    assert!(rt.state.hover_preview.is_visible());
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Default::default() });
    assert!(rt.state.bar.open);
    assert!(!rt.state.hover_preview.is_active(), "command bar must dismiss hover preview");
    send_key(&mut rt, Key::Escape, Mods::default());
    rt.pointer_move(100.0, 200.0);
    rt.frame(1.0 / 60.0);

    // Collapsing sidebar dismisses hover preview.
    hover_key(&mut rt, &format!("tab-{}", bg2.0));
    rt.frame(0.400);
    assert!(rt.state.hover_preview.is_visible());
    send_key(&mut rt, Key::Command('s'), Mods { cmd: true, ..Default::default() });
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.sidebar);
    assert!(!rt.state.hover_preview.is_active(), "sidebar collapse must dismiss hover preview");
}

#[test]
fn reduced_motion_and_disabled_app_inactive_states() {
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    replay.borrow_mut().world = World::default();
    let mut s = State::with(
        std::path::PathBuf::from("/nonexistent"),
        Config::default(),
        Theme::default_theme(),
        Browser::new_profile(),
        vec![],
        engine,
    );
    let sp = s.b.active_space;
    let a = s.b.new_tab(sp, "https://example.com/a").unwrap();
    let b = s.b.new_tab(sp, "https://example.com/b").unwrap();
    s.b.tab_mut(a).unwrap().title = "Alpha".into();
    s.b.tab_mut(b).unwrap().title = "Beta".into();
    s.b.select_tab(a).unwrap();
    s.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 1024.0), Env::new(true, 1.0));
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);

    hover_key(&mut rt, &format!("tab-{}", b.0));
    rt.frame(0.400);
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "hover-preview"), "preview renders cleanly under reduced motion");

    // Switching apps (`app_active = false`) disables and dismisses hover preview.
    replay.borrow_mut().world.app_active = false;
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.hover_preview.is_active(), "inactive app must dismiss hover preview");
    assert!(!has_key(&rt, "hover-preview"));
}

#[test]
fn preserves_direct_minus_pinned_hover_native_text_only_and_drag_cancel() {
    let (mut rt, replay) = runtime_with((1280.0, 1024.0), |s| {
        s.engine_live = true;
        let sp = s.b.active_space;
        // Open kept tab (has direct `−` button when hovered).
        let kept = s.b.new_tab(sp, "https://forestis.it/spa").unwrap();
        s.b.tab_mut(kept).unwrap().title = "Forestis — Spa".into();
        s.b.tab_mut(kept).unwrap().loading = false;
        s.b.keep_tab(kept).unwrap();
        // Native settings tab (inactive, open).
        s.open_settings();
        let settings_tab = s.b.current().active.unwrap();
        s.pages.attach_live(settings_tab, s.b.tab_jar(settings_tab));
        let first_regular = s.b.current().tabs[0];
        s.b.select_tab(first_regular).unwrap();
    });
    let sp = rt.state.b.current();
    let active = sp.active.unwrap();
    let kept = sp.kept[0];
    let pin = sp.pinned[0];
    let settings_tab = sp
        .tabs
        .iter()
        .copied()
        .find(|&id| rt.state.is_native_tab(id))
        .expect("native settings tab");

    // 1. Hover open kept tab -> preview appears without closed cue; direct `−` closes page while
    //    keeping link and dismisses preview without activating kept tab.
    hover_key(&mut rt, &format!("tab-{}", kept.0));
    rt.frame(0.400);
    assert!(rt.state.hover_preview.is_visible());
    rt.frame(1.0 / 60.0);
    assert!(!has_key(&rt, "hover-preview-kept-cue-0"), "open kept tab must not show Kept · Closed cue");
    assert!(has_key(&rt, &format!("tab-close-{}", kept.0)));
    click_key(&mut rt, &format!("tab-close-{}", kept.0));
    assert!(!rt.state.b.tab(kept).unwrap().open, "direct − must close page while keeping link");
    assert!(rt.state.b.current().kept.contains(&kept));
    assert_eq!(rt.state.b.current().active, Some(active));
    assert!(!rt.state.hover_preview.is_active());

    // 2. Hover non-active pinned tile -> preview shows cleanly.
    rt.pointer_move(700.0, 500.0);
    rt.frame(0.5);
    hover_key(&mut rt, &format!("pin-{}", pin.0));
    rt.frame(0.400);
    assert_eq!(rt.state.hover_preview.visible_target(), Some(PreviewTarget::Tab(pin)));
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "hover-preview"));

    // 3. Starting a drag cancels visible hover preview immediately via suppression gate.
    rt.update(|s, _| {
        s.drag = Some(lointain::drag::Drag::at(pin, lointain::drag::Spot::Gap { pinned: true, gap: 0 }));
    });
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.hover_preview.is_active());
    assert!(!has_key(&rt, "hover-preview"));
    rt.update(|s, _| s.drag = None);
    rt.pointer_move(700.0, 500.0);
    rt.frame(0.5);

    // 4. Native internal tab (`lointain://settings`) renders text-only with ZERO captureScreenshot.
    let sent_before = replay.borrow().sent.len();
    hover_key(&mut rt, &format!("tab-{}", settings_tab.0));
    rt.frame(0.400);
    assert_eq!(rt.state.hover_preview.visible_target(), Some(PreviewTarget::Tab(settings_tab)));
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "hover-preview"));
    assert!(!has_key(&rt, "hover-preview-shot"), "native settings tab must stay text-only");
    assert!(
        replay.borrow().sent[sent_before..]
            .iter()
            .all(|c| !matches!(c, Command::Cdp { method, .. } if method == "Page.captureScreenshot")),
        "must never send captureScreenshot for native internal tabs"
    );
}

#[test]
fn sidebar_scroll_dismisses_preview_and_late_events_after_close_are_rejected() {
    let (mut rt, replay) = runtime_with((1280.0, 1024.0), |s| {
        s.engine_live = true;
    });
    let active = rt.state.b.current().active.unwrap();
    let bg = rt.state.b.current().tabs.iter().copied().find(|&id| id != active).unwrap();
    rt.state.pages.attach_live(bg, rt.state.b.tab_jar(bg));

    hover_key(&mut rt, &format!("tab-{}", bg.0));
    rt.frame(0.400);
    assert!(rt.state.hover_preview.is_visible());

    // Simulate sidebar scroll container advancing -> immediately dismisses preview.
    rt.state.hover_preview.scroll_offset.set(48.0);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.hover_preview.is_active(), "sidebar scroll must immediately dismiss hover preview");
    assert!(!has_key(&rt, "hover-preview"));

    // Grab the in-flight CDP id and close tab before CdpResult arrives -> rejected cleanly.
    let cid = replay
        .borrow()
        .sent
        .iter()
        .rev()
        .find_map(|c| match c {
            Command::Cdp { id, method, .. } if method == "Page.captureScreenshot" => Some(*id),
            _ => None,
        })
        .expect("hover preview must have issued an in-flight Page.captureScreenshot CDP call");
    rt.update(|s, _| s.close(bg));
    rt.frame(1.0 / 60.0);
    replay.borrow_mut().deliver(Event::CdpResult {
        id: cid,
        tab: bg.into(),
        ok: true,
        result: sample_png_cdp_json(10, 20, 30),
    });
    for _ in 0..8 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.hover_preview.cache.is_empty(), "late CdpResult for closed tab must never cache");
}

#[test]
fn hovering_sidebar_tabs_keeps_pointer_cursor_without_flickering_to_default() {
    let (mut rt, _replay) = runtime_with((1280.0, 1024.0), |_| {});
    let active = rt.state.b.current().active.unwrap();
    let bg = rt.state.b.current().tabs.iter().copied().find(|&id| id != active).unwrap();

    for tab in [bg, active] {
        let key = format!("tab-{}", tab.0);
        let r = rect_of(&rt, &key);
        let y = r[1] + r[3] * 0.5;
        // Sweep across the entire row width (mark button, favicon, title, close button)
        // so any child/gap that accidentally resets the cursor to Default is caught.
        for step in 0..=20 {
            let x = r[0] + 4.0 + (r[2] - 8.0) * (step as f32 / 20.0);
            rt.pointer_move(x, y);
            rt.frame(1.0 / 60.0);
            assert_eq!(
                rt.cursor(),
                rune::Cursor::Pointer,
                "cursor flickered off Pointer at step {step} (x={x:.1}, y={y:.1}) on {key}"
            );
        }
        // Hold hover past the 380ms hover-preview reveal and across several frames.
        for frame in 0..10 {
            rt.frame(0.05);
            assert_eq!(
                rt.cursor(),
                rune::Cursor::Pointer,
                "cursor flickered off Pointer on frame {frame} while hovering {key}"
            );
        }
    }
}
