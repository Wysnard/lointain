//! What a tab keeps from Chromium's per-tab news: the first title of a kept link, and a normal
//! page's icon kept for its site.

use lointain::state::State;
use lointain_core::Browser;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_engine::Event;
use lointain_engine::seam::{Replay, Step};
use rune::{App, Env, Runtime};
use std::cell::RefCell;
use std::rc::Rc;

fn app(tweak: impl FnOnce(&mut Browser)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    let name = std::thread::current().name().unwrap_or("tab-events").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-tab-events-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut b = Browser::new("Personal");
    let sp = b.active_space;
    let t = b.new_tab(sp, "https://fieldnotes.travel/dolomites").unwrap();
    b.tab_mut(t).unwrap().loading = false;
    b.select_tab(t).unwrap();
    tweak(&mut b);
    let mut st = State::with(dir, Config::default(), Theme::default_theme(), b, vec![], Default::default(), engine);
    st.bar_inline = true;
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(st));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    (rt, replay)
}

#[test]
fn a_kept_link_with_no_saved_title_keeps_the_first_one_chromium_reports() {
    let (mut rt, replay) = app(|b| {
        let t = b.current().active.unwrap();
        let tab = b.tab_mut(t).unwrap();
        tab.saved_url = Some(tab.url.clone());
        tab.saved_title = None;
    });
    let t = rt.state.b.current().active.unwrap();
    replay.borrow_mut().deliver(Event::Title(t.0, "The Dolomites".into()));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.b.tab(t).unwrap().saved_title.as_deref(), Some("The Dolomites"));
}

#[test]
fn a_normal_pages_icon_is_kept_for_its_site() {
    let (mut rt, replay) = app(|_| {});
    let t = rt.state.b.current().active.unwrap();
    replay.borrow_mut().deliver(Event::FaviconRgba(t.0, 1, 1, vec![255, 0, 0, 255]));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.host_icons.contains_key("fieldnotes.travel"), "kept for the site");
    assert!(rt.state.nav_history.private_host_icons.is_empty(), "not filed as a private page's icon");
    assert!(rt.state.favicons.contains_key(&t));
}
