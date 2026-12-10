//! Private browsing's promise, checked on the whole app (state, poll, engine events), headless:
//! random sequences of what a person and Chromium do, and after every step, nothing a private
//! page touched has reached history, the saved session, the reopen list, the icon folder, or a
//! normal cookie jar. Every private address has "secret" in it and no normal one does, so a leak
//! is a substring search. Sampled: a fixed seed list, many steps each (see `SEQUENCES`).

use std::cell::RefCell;
use std::rc::Rc;

use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::{Browser, TabId};
use lointain_engine::seam::{Replay, Step};
use lointain_engine::{Command, Event};
use rune::{App, Env, Runtime};

const SEQUENCES: u64 = 300;
const STEPS: usize = 60;

/// xorshift64: deterministic, no dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn app(name: &str) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(vec![Step::Got(Event::Ready)]);
    let dir = std::env::temp_dir().join(format!("lointain-private-props-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let s = State::with(dir, Config::default(), Theme::default_dark(), Browser::first_run(&Config::default().spaces), vec![], Default::default(), engine);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.engine_live, "Ready reached the app");
    (rt, replay)
}

/// An address for a page in this tab (or space): secret when private.
fn address(private: bool, n: u64) -> String {
    if private { format!("https://secret{n}.example/p") } else { format!("https://open{n}.example/p") }
}

fn deliver(rt: &mut Runtime<State>, replay: &RefCell<Replay>, e: Event) {
    replay.borrow_mut().deliver(e);
    rt.frame(1.0 / 60.0);
}

/// Every promise, after one step. `step` names it for the failure message.
fn check(rt: &Runtime<State>, replay: &RefCell<Replay>, step: &str, created_private: &mut Vec<u64>, was_open: &mut bool) {
    let s = &rt.state;
    let bad: Vec<String> = s.b.check();
    assert!(bad.is_empty(), "after {step}: model invariants broken: {bad:?}");
    for h in &s.history {
        assert!(!h.url.contains("secret") && !h.title.contains("secret"), "after {step}: history holds a private page: {h:?}");
    }
    let saved = serde_json::to_string(&lointain_core::session::save(&s.b, &s.history)).unwrap();
    assert!(!saved.contains("secret"), "after {step}: the saved session holds a private page: {saved}");
    assert!(s.host_icons.keys().all(|h| !h.contains("secret")), "after {step}: a private site's icon is kept");
    if let Ok(dir) = std::fs::read_dir(s.dir.join("favicons")) {
        for f in dir.flatten() {
            assert!(!f.file_name().to_string_lossy().contains("secret"), "after {step}: a private icon was written to disk: {:?}", f.path());
        }
    }
    let r = replay.borrow();
    for c in &r.sent {
        match c {
            Command::CreateTab { url, .. } => assert!(!url.contains("secret"), "after {step}: a private page was made in the normal cookie jar: {c:?}"),
            Command::CreatePrivateTab { tab, url } => {
                assert!(url.contains("secret"), "after {step}: a normal page was made in the private jar: {c:?}");
                if !created_private.contains(tab) {
                    created_private.push(*tab);
                }
            }
            _ => {}
        }
    }
    let open = s.b.private_space().is_some();
    if *was_open && !open {
        // The session just ended: Chromium let its jar go after the last private page was made,
        // every private page it made was closed, and nothing private is left to reopen.
        let last_create = r.sent.iter().rposition(|c| matches!(c, Command::CreatePrivateTab { .. }));
        let last_end = r.sent.iter().rposition(|c| *c == Command::EndPrivate);
        assert!(last_end.is_some() && last_end > last_create, "after {step}: private browsing ended without EndPrivate after its last page");
        for t in created_private.drain(..) {
            assert!(r.sent.contains(&Command::CloseTab(t)), "after {step}: private page {t} was never closed in Chromium");
        }
    }
    if !open {
        assert!(s.closed.iter().all(|(_, u)| !u.contains("secret")), "after {step}: ⇧⌘T could bring back a private page: {:?}", s.closed);
        assert!(s.b.tabs.values().all(|t| !t.url.contains("secret")), "after {step}: a private tab outlived private browsing");
    }
    *was_open = open;
}

#[test]
fn nothing_private_survives_or_leaks() {
    for seed in 1..=SEQUENCES {
        let (mut rt, replay) = app(&format!("seed{seed}"));
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut n = 0u64;
        let mut created_private = vec![];
        let mut was_open = false;
        let mut log: Vec<String> = vec![];
        for _ in 0..STEPS {
            n += 1;
            let tabs: Vec<TabId> = rt.state.b.tabs.keys().copied().collect();
            let pick = |rng: &mut Rng| tabs.get(rng.below(tabs.len().max(1))).copied();
            let step = match rng.below(12) {
                0 | 1 => {
                    rt.state.open_private();
                    "⇧⌘N".to_string()
                }
                2 | 3 => {
                    let u = address(rt.state.b.in_private(), n);
                    rt.state.open_tab(&u);
                    format!("open {u}")
                }
                4 => match pick(&mut rng) {
                    Some(t) => {
                        rt.state.close(t);
                        format!("close {t:?}")
                    }
                    None => "close nothing".into(),
                },
                5 => {
                    rt.state.reopen();
                    "⇧⌘T".into()
                }
                6 => {
                    rt.state.end_private();
                    "end private".into()
                }
                7 => {
                    let i = rng.below(rt.state.b.spaces.len());
                    let id = rt.state.b.spaces[i].id;
                    rt.state.switch_space(id);
                    format!("switch to {id:?}")
                }
                8 => match pick(&mut rng) {
                    Some(t) => {
                        let u = address(rt.state.b.is_private(t), n);
                        let secret = rt.state.b.is_private(t);
                        deliver(&mut rt, &replay, Event::Url(t.0, u.clone()));
                        deliver(&mut rt, &replay, Event::Title(t.0, if secret { format!("secret title {n}") } else { format!("open title {n}") }));
                        deliver(&mut rt, &replay, Event::Loading { tab: t.0, loading: false, back: true, forward: false, secure: true });
                        deliver(&mut rt, &replay, Event::FaviconRgba(t.0, 1, 1, vec![255, 0, 0, 255]));
                        format!("{t:?} loads {u}")
                    }
                    None => "no load".into(),
                },
                9 => match pick(&mut rng) {
                    Some(t) => {
                        let u = address(rt.state.b.is_private(t), n);
                        let (fg, private) = (rng.below(2) == 0, rt.state.b.is_private(t));
                        deliver(&mut rt, &replay, Event::OpenTab { from: t.0, url: u.clone(), foreground: fg, private });
                        format!("{t:?} opens a tab {u}")
                    }
                    None => "no popup".into(),
                },
                10 => match pick(&mut rng) {
                    Some(t) => {
                        let u = address(rt.state.b.is_private(t), n);
                        deliver(&mut rt, &replay, Event::LoadFailed(t.0, u.clone()));
                        format!("{t:?} fails {u}")
                    }
                    None => "no failure".into(),
                },
                _ => {
                    // Another app's link is never private, wherever you are.
                    let u = address(false, n);
                    deliver(&mut rt, &replay, Event::OpenUrl(u.clone()));
                    format!("outside link {u}")
                }
            };
            rt.frame(1.0 / 60.0);
            log.push(step);
            let at = format!("seed {seed}: {}", log.join(" → "));
            check(&rt, &replay, &at, &mut created_private, &mut was_open);
        }
    }
}
