//! Private browsing's promise, checked on the whole app (state, poll, engine events), headless:
//! random sequences of what a person and Chromium do, and after every step, nothing a private
//! page touched has reached history, the saved session, the reopen list, the icon folder, or a
//! normal cookie jar. Every private address has "secret" in it and no normal one does, so a leak
//! is a substring search. Sampled: a fixed seed list, many steps each (see `SEQUENCES`).

use lointain_engine::PageKey;
use lointain_engine::tab_page;
use std::cell::RefCell;
use std::rc::Rc;

use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::theme::Theme;
use lointain_core::{Browser, TabId};
use lointain_engine::seam::{Replay, Step};
use lointain_engine::{Command, Event};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

const SEQUENCES: u64 = 300;
const STEPS: usize = 60;
/// The seeds run in this many tests, so the harness spreads them over the cores (each seed is its
/// own app; nothing is shared between them).
const SHARDS: u64 = 12;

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
    let dir = std::env::temp_dir().join(format!("lointain-private-props-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(dir, Config::default(), Theme::default_theme(), Browser::new_profile(), vec![], engine);
    s.bar_inline = true; // the bar draws in the main window, where the keys typed here reach it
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

fn press(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

/// Opens the bar or find with ⌘`key` (first closing what was open) and types `text` into it.
fn typed(rt: &mut Runtime<State>, key: char, text: &str) {
    if rt.state.bar.open {
        press(rt, Key::Escape, Mods::default());
        press(rt, Key::Escape, Mods::default());
    }
    press(rt, Key::Command(key), CMD);
    if !rt.state.bar.open {
        return; // a dialog on screen comes first, and so do Settings' and History's own fields
    }
    for c in text.chars() {
        press(rt, Key::Text(c.to_string()), Mods::default());
    }
    // Without this the steps that type could stop testing anything and nobody would see it.
    assert_eq!(rt.state.bar.query.text, text, "typing reaches the field ⌘{key} opened");
}

const CMD: Mods = Mods { cmd: true, shift: false, alt: false, ctrl: false, logo: false };

/// Every promise, after one step. `step` names it for the failure message.
fn check(rt: &mut Runtime<State>, replay: &RefCell<Replay>, step: &str, was_open: &mut bool) {
    // The bar, as a person outside private browsing would search it: no private page shows.
    if !rt.state.b.in_private() && !rt.state.bar.open {
        let q = std::mem::replace(&mut rt.state.bar.query, rune::TextEdit::new("secret"));
        // Tabs, history and spaces only: a search or an address just repeats what was typed.
        use lointain_core::commands::Target;
        let found: Vec<String> = rt.state.results().iter().filter(|i| !matches!(i.target, Target::Search(_) | Target::Open(_))).map(|i| format!("{} {}", i.title, i.subtitle)).collect();
        rt.state.bar.query = q;
        assert!(found.iter().all(|f| !f.contains("secret")), "after {step}: a normal space's bar offers a private page: {found:?}");
    }
    let s = &rt.state;
    let bad: Vec<String> = s.b.check();
    assert!(bad.is_empty(), "after {step}: model invariants broken: {bad:?}");
    for h in &s.history {
        assert!(!h.url.contains("secret") && !h.title.contains("secret"), "after {step}: history holds a private page: {h:?}");
    }
    assert_eq!(s.check_history(), Vec::<String>::new(), "after {step}: the history database has what the list has");
    let saved = serde_json::to_string(&lointain_core::session::save(&s.b)).unwrap();
    assert!(!saved.contains("secret"), "after {step}: the saved session holds a private page: {saved}");
    assert!(s.host_icons.keys().all(|h| !h.contains("secret")), "after {step}: a private site's icon is kept");
    if let Ok(dir) = std::fs::read_dir(s.dir.join("favicons")) {
        for f in dir.flatten() {
            assert!(!f.file_name().to_string_lossy().contains("secret"), "after {step}: a private icon was written to disk: {:?}", f.path());
        }
    }
    let r = replay.borrow();
    // The pages alive in the private jar, by key: a closed tab's page moves to a key of its own and
    // from there to the tab it comes back in, so each is followed from key to key.
    let mut private_pages: Vec<PageKey> = vec![];
    for c in &r.sent {
        match c {
            Command::CreateTab { tab, url, .. } => {
                assert!(!url.contains("secret"), "after {step}: a private page was made in the normal cookie jar: {c:?}");
                private_pages.retain(|k| k != tab);
            }
            Command::CreatePrivateTab { tab, url } => {
                assert!(url.contains("secret"), "after {step}: a normal page was made in the private jar: {c:?}");
                if !private_pages.contains(tab) {
                    private_pages.push(*tab);
                }
            }
            Command::HoldTab { tab: from, hold: to, .. } | Command::PromoteTab { from, to } => {
                if let Some(k) = private_pages.iter_mut().find(|k| *k == from) {
                    *k = *to;
                }
            }
            Command::CloseTab(t) => private_pages.retain(|k| k != t),
            // A page still open now keeps the private jar, with its cookies, alive.
            Command::EndPrivate => assert!(private_pages.is_empty(), "after {step}: private pages {private_pages:?} were still open in Chromium when private browsing ended"),
            Command::Navigate { tab, url } => {
                assert_eq!(url.contains("secret"), private_pages.contains(tab), "after {step}: a page crossed the private line in place: {c:?}");
            }
            _ => {}
        }
    }
    let open = s.b.private_space().is_some();
    if *was_open && !open {
        // The session just ended: Chromium let its jar go after the last private page was made.
        let last_create = r.sent.iter().rposition(|c| matches!(c, Command::CreatePrivateTab { .. }));
        let last_end = r.sent.iter().rposition(|c| *c == Command::EndPrivate);
        assert!(last_end.is_some() && last_end > last_create, "after {step}: private browsing ended without EndPrivate after its last page");
    }
    if !open {
        assert!(!s.find.searched.contains("secret") && !s.bar.query.text.contains("secret"), "after {step}: words typed on a private page outlived it: find {:?}, bar {:?}", s.find.searched, s.bar.query.text);
        assert!(s.closed.iter().all(|c| !c.tab.url.contains("secret")), "after {step}: ⇧⌘T could bring back a private page: {:?}", s.closed);
        assert!(s.b.tabs.values().all(|t| !t.url.contains("secret")), "after {step}: a private tab outlived private browsing");
    }
    *was_open = open;
}

macro_rules! shards {
    ($($name:ident = $i:literal),* $(,)?) => {
        $(#[test]
        fn $name() {
            sequences((1..=SEQUENCES).filter(|seed| seed % SHARDS == $i));
        })*
        /// Every seed runs in exactly one shard.
        #[test]
        fn the_shards_cover_every_seed_once() {
            let shards = [$($i),*];
            assert_eq!(shards.len() as u64, SHARDS);
            for seed in 1..=SEQUENCES {
                assert_eq!(shards.iter().filter(|&&i| seed % SHARDS == i).count(), 1, "seed {seed}");
            }
        }
    };
}

shards!(
    nothing_private_survives_or_leaks_0 = 0, nothing_private_survives_or_leaks_1 = 1, nothing_private_survives_or_leaks_2 = 2,
    nothing_private_survives_or_leaks_3 = 3, nothing_private_survives_or_leaks_4 = 4, nothing_private_survives_or_leaks_5 = 5,
    nothing_private_survives_or_leaks_6 = 6, nothing_private_survives_or_leaks_7 = 7, nothing_private_survives_or_leaks_8 = 8,
    nothing_private_survives_or_leaks_9 = 9, nothing_private_survives_or_leaks_10 = 10, nothing_private_survives_or_leaks_11 = 11,
);

fn sequences(seeds: impl Iterator<Item = u64>) {
    for seed in seeds {
        let (mut rt, replay) = app(&format!("seed{seed}"));
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut n = 0u64;
        let mut was_open = false;
        let mut log: Vec<String> = vec![];
        for _ in 0..STEPS {
            n += 1;
            let tabs: Vec<TabId> = rt.state.b.tabs.keys().copied().collect();
            let pick = |rng: &mut Rng| tabs.get(rng.below(tabs.len().max(1))).copied();
            let step = match rng.below(22) {
                12 | 13 => {
                    // ⌘T, an address, then Enter, ⌘↵ or ⇧⌘↵. The address is one already open on
                    // either side, or a new one for this side, so a jump across the line shows.
                    let open: Vec<String> = rt.state.b.tabs.values().map(|t| t.url.clone()).collect();
                    let private_here = rt.state.b.in_private();
                    let how = rng.below(3);
                    let to_private = private_here || how == 2;
                    let u = match open.get(rng.below(open.len() + 2)) {
                        Some(u) if u.contains("secret") == to_private => u.clone(),
                        _ => address(to_private, n),
                    };
                    typed(&mut rt, 't', u.trim_start_matches("https://"));
                    let mods = match how { 0 => Mods::default(), 1 => CMD, _ => Mods { cmd: true, shift: true, ..Default::default() } };
                    press(&mut rt, Key::Enter, mods);
                    format!("bar {u} {}", ["↵", "⌘↵", "⇧⌘↵"][how])
                }
                14 => {
                    // ⌘L on the active page, the same site again.
                    let Some(t) = rt.state.b.current().active else { continue };
                    let u = address(rt.state.b.is_private(t), n);
                    typed(&mut rt, 'l', u.trim_start_matches("https://"));
                    press(&mut rt, Key::Enter, Mods::default());
                    format!("⌘L {u}")
                }
                15 => {
                    let w = if rt.state.b.in_private() { "secret words" } else { "open words" };
                    typed(&mut rt, 'f', w);
                    press(&mut rt, Key::Escape, Mods::default());
                    format!("find {w}")
                }
                16 => {
                    // A popup window's link, or a page that already closed: Chromium says which
                    // profile asked.
                    let private = rt.state.b.private_space().is_some() && rng.below(2) == 0;
                    let u = address(private, n);
                    deliver(&mut rt, &replay, Event::OpenTab { from: tab_page(1_000_000 + n), url: u.clone(), foreground: true, private });
                    format!("popup opens {u}")
                }
                17 => {
                    let id = ["space.delete", "space.next", "space.prev", "tab.close", "tab.reopen", "private.end", "private.open"][rng.below(7)];
                    deliver(&mut rt, &replay, Event::Shortcut(id.into()));
                    format!("key {id}")
                }
                18 => match pick(&mut rng) {
                    Some(t) => {
                        // A drag to another space (refused across the private line).
                        let sp = rt.state.b.spaces[rng.below(rt.state.b.spaces.len())].id;
                        let _ = rt.state.b.place_tab(t, sp, false, 0);
                        format!("drag {t:?} to {sp:?}")
                    }
                    None => "no drag".into(),
                },
                19 => {
                    press(&mut rt, Key::Escape, Mods::default());
                    "esc".into()
                }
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
                        let secret = rt.state.b.is_private(t);
                        // Now and then a private page is on an address normal history already
                        // holds (the same mail page opened both ways): its "secret" title must
                        // still not reach that history entry.
                        let shared = if secret && !rt.state.history.is_empty() && rng.below(3) == 0 {
                            Some(rt.state.history[rng.below(rt.state.history.len())].url.clone())
                        } else {
                            None
                        };
                        let u = shared.unwrap_or_else(|| address(secret, n));
                        deliver(&mut rt, &replay, Event::Url(t.into(), u.clone()));
                        deliver(&mut rt, &replay, Event::Title(t.into(), if secret { format!("secret title {n}") } else { format!("open title {n}") }));
                        deliver(&mut rt, &replay, Event::Loading { tab: t.into(), loading: false, back: true, forward: false, secure: true });
                        deliver(&mut rt, &replay, Event::FaviconRgba(t.into(), 1, 1, vec![255, 0, 0, 255]));
                        deliver(&mut rt, &replay, Event::Loaded(t.into()));
                        format!("{t:?} loads {u}")
                    }
                    None => "no load".into(),
                },
                9 => match pick(&mut rng) {
                    Some(t) => {
                        let u = address(rt.state.b.is_private(t), n);
                        let (fg, private) = (rng.below(2) == 0, rt.state.b.is_private(t));
                        deliver(&mut rt, &replay, Event::OpenTab { from: t.into(), url: u.clone(), foreground: fg, private });
                        format!("{t:?} opens a tab {u}")
                    }
                    None => "no popup".into(),
                },
                10 => match pick(&mut rng) {
                    Some(t) => {
                        let u = address(rt.state.b.is_private(t), n);
                        deliver(&mut rt, &replay, Event::LoadFailed(t.into(), u.clone()));
                        // Now and then a retry brings the page after all: its visit is due then.
                        let back = rng.below(2) == 0;
                        if back {
                            deliver(&mut rt, &replay, Event::Url(t.into(), u.clone()));
                            deliver(&mut rt, &replay, Event::Loaded(t.into()));
                        }
                        format!("{t:?} fails {u}{}", if back { ", then loads" } else { "" })
                    }
                    None => "no failure".into(),
                },
                20 => {
                    // A closed tab's page says whether it holds typed text, and gives itself a title.
                    let holds: Vec<PageKey> = replay.borrow().sent.iter().filter_map(|c| if let Command::HoldTab { hold, .. } = c { Some(*hold) } else { None }).collect();
                    match holds.last().copied() {
                        Some(tab) => {
                            let busy = rng.below(3) > 0;
                            if busy {
                                deliver(&mut rt, &replay, Event::BusyReason { tab, req: 0, why: "typing".into() });
                            }
                            deliver(&mut rt, &replay, Event::Busy { tab, req: 0, busy });
                            format!("closed page {tab} busy={busy}")
                        }
                        None => "no closed page".into(),
                    }
                }
                21 => {
                    // The active tab in a folder of its own, let go: to the shelf, never from private.
                    let s = &mut rt.state;
                    let (space, tab) = (s.b.active_space, s.b.current().active);
                    match tab.and_then(|t| s.b.create_folder(space, if s.b.in_private() { "secret folder" } else { "folder" }, lointain_core::Section::Regular, &[t]).ok()) {
                        Some(folder) => {
                            s.let_go_folder(folder);
                            format!("let go of a folder with {tab:?}")
                        }
                        None => "no folder".into(),
                    }
                }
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
            check(&mut rt, &replay, &at, &mut was_open);
        }
    }
}
