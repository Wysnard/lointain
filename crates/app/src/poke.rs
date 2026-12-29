//! Dev and test hook: `LOINTAIN_POKE="6:bar,7.5:type=wiki,9:down,10:enter"` drives the running
//! app through the same code paths a key press takes, at seconds after start. macOS will not
//! let scripts send real keystrokes without accessibility rights, so live checks use this.
//! Every step prints `[poke] …` to stderr. Unset, it does nothing.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;

use lointain_engine as engine;
use rune::{TextEdit, Tx};

use crate::state::State;

/// 0 = uninitialized, 1 = disabled (idle fast path), 2 = active poke plan.
static POKE_STATE: AtomicU8 = AtomicU8::new(0);

thread_local! {
    static KEEP_BAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// True after a `keep-bar` step: the bar then stays open when the app loses focus, so a
/// test shot still finds it even when someone is using the machine meanwhile.
pub fn keeps_bar() -> bool {
    KEEP_BAR.with(|k| k.get())
}

struct Plan {
    start: Instant,
    steps: Vec<(f64, String)>,
}

thread_local! {
    static PLAN: RefCell<Option<Plan>> = RefCell::new(
        std::env::var("LOINTAIN_POKE").ok().filter(|v| !v.is_empty()).map(|v| {
            POKE_STATE.store(2, Ordering::Release);
            Plan { start: Instant::now(), steps: parse(&v) }
        })
    );
}

fn parse(v: &str) -> Vec<(f64, String)> {
    let mut steps: Vec<(f64, String)> =
        v.split(',').filter_map(|p| p.split_once(':')).filter_map(|(t, a)| Some((t.trim().parse().ok()?, a.trim().to_string()))).collect();
    steps.sort_by(|a, b| a.0.total_cmp(&b.0));
    steps.reverse();
    steps
}

/// Runs the steps that are due. True when it changed something.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    match POKE_STATE.load(Ordering::Relaxed) {
        1 => return false,
        0 => {
            if std::env::var("LOINTAIN_POKE").ok().is_some_and(|v| !v.is_empty()) {
                POKE_STATE.store(2, Ordering::Release);
            } else {
                POKE_STATE.store(1, Ordering::Release);
                return false;
            }
        }
        _ => {}
    }
    let due: Vec<String> = PLAN.with(|p| {
        let mut p = p.borrow_mut();
        let Some(plan) = p.as_mut() else {
            POKE_STATE.store(1, Ordering::Release);
            return Vec::new();
        };
        let now = plan.start.elapsed().as_secs_f64();
        let mut due = Vec::new();
        while plan.steps.last().is_some_and(|(t, _)| *t <= now) {
            due.push(plan.steps.pop().unwrap().1);
        }
        if plan.steps.is_empty() && due.is_empty() {
            *p = None;
            POKE_STATE.store(1, Ordering::Release);
        } else if let Some((t, _)) = plan.steps.last() {
            tx.wake_after(std::time::Duration::from_secs_f64((t - now).max(0.01)));
        }
        due
    });
    for step in &due {
        eprintln!("[poke] {step}");
        run(s, step, tx);
    }
    !due.is_empty()
}

fn run(s: &mut State, step: &str, tx: &mut Tx) {
    let (name, arg) = step.split_once('=').unwrap_or((step, ""));
    match name {
        "bar" => s.open_bar(crate::state::BarMode::NewTab, tx),
        "toggle-bar" => s.shortcut("bar.open", tx),
        "edit" => s.shortcut("bar.edit", tx),
        "close" => s.shortcut("tab.close", tx),
        "reopen" => s.shortcut("tab.reopen", tx),
        "next-tab" => s.shortcut("tab.next", tx),
        "next-space" => s.shortcut("space.next", tx),
        // The History tab's own actions: "clear-history=today" (hour, today, week, all) and
        // "remove-page=URL".
        "clear-history" => {
            use lointain_core::history::ClearRange;
            let range = match arg {
                "hour" => ClearRange::LastHour,
                "today" => ClearRange::Today,
                "week" => ClearRange::Last7Days,
                _ => ClearRange::All,
            };
            s.clear_history(range);
        }
        // The pages in the list, oldest first.
        "history?" => {
            let urls: Vec<&str> = s.history.iter().map(|h| h.url.as_str()).collect();
            eprintln!("[poke] history {}: {}", urls.len(), urls.join(" "));
        }
        "remove-page" => s.remove_history_urls(vec![arg.to_string()]),
        "sidebar" => s.shortcut("sidebar.toggle", tx),
        // A key as the page would send it: "key=cmd+s" goes through the page side's table,
        // exactly as a key press in the page does (a bound key runs its command, else nothing).
        "key" => match lointain_core::keys::Chord::parse(arg) {
            Ok(c) => match engine::shortcut_for(c.key.vk(), c.flags()) {
                Some(id) => {
                    eprintln!("[poke] key {} -> {id}", c.text());
                    s.shortcut(&id, tx)
                }
                None => eprintln!("[poke] key {} -> page", c.text()),
            },
            Err(e) => eprintln!("[poke] key {arg}: {e}"),
        },
        // A real key event into the page, through AppKit: "press=cmd+s" or "press=esc".
        // "hold=ctrl+d" keeps the key down for five repeats.
        "press" | "hold" => {
            if arg.eq_ignore_ascii_case("esc") || arg.eq_ignore_ascii_case("escape") {
                if let Some(t) = s.b.current().active {
                    eprintln!("[poke] press esc into the page");
                    engine::send_key(t.0, 53, '\x1b', 0, 0);
                }
            } else {
                match lointain_core::keys::Chord::parse(arg) {
                    Ok(c) => {
                        let lointain_core::keys::Key::Char(ch) = c.key else { return };
                        const MAC: &str = "asdfhgzxcv_bqweryt123465=97-80]ou[ip_lj'k;\\,/nm.";
                        let mac = MAC.find(ch).map(|i| i as u16).unwrap_or(0);
                        if let Some(t) = s.b.current().active {
                            eprintln!("[poke] {name} {} into the page", c.text());
                            engine::send_key(t.0, mac, ch, c.flags(), if name == "hold" { 5 } else { 0 });
                        }
                    }
                    Err(e) => eprintln!("[poke] press {arg}: {e}"),
                }
            }
        }
        // A real key into whichever window has the keys: "press-window=l", "press-window=esc",
        // "press-window=cmd+2", "hold-window=l" (kept down for five repeats).
        "press-window" | "hold-window" => {
            const MAC: &str = "asdfhgzxcv_bqweryt123465=97-80]ou[ip_lj'k;\\,/nm.";
            let (mac, ch) = match arg {
                "esc" => (53, '\x1b'),
                "enter" => (36, '\r'),
                "down" => (125, '\u{F701}'),
                "up" => (126, '\u{F700}'),
                _ if arg.contains('+') => match lointain_core::keys::Chord::parse(arg) {
                    Ok(lointain_core::keys::Chord { key: lointain_core::keys::Key::Char(c), .. }) => (MAC.find(c).unwrap_or(0) as u16, c),
                    _ => return eprintln!("[poke] {name} {arg}: no such chord"),
                },
                _ => match arg.chars().next().and_then(|c| Some((MAC.find(c)? as u16, c))) {
                    Some(k) => k,
                    None => return eprintln!("[poke] {name} {arg}: no such key"),
                },
            };
            let mods = lointain_core::keys::Chord::parse(arg).map_or(0, |c| c.flags());
            engine::press_in_key_window(mac, ch, mods, if name == "hold-window" { 5 } else { 0 });
        }
        // ⌘ held over the page: "modifiers=cmd", with a letter "modifiers=cmd+j", let go "modifiers=".
        "modifiers" => {
            const MAC: &str = "asdfhgzxcv_bqweryt123465=97-80]ou[ip_lj'k;\\,/nm.";
            let letter = arg.strip_prefix("cmd+").and_then(|l| l.chars().next()).and_then(|c| Some((MAC.find(c)? as u16, c)));
            if let Some(t) = s.b.current().active {
                engine::hold_modifiers(t.0, if arg.starts_with("cmd") { 128 } else { 0 }, letter);
            }
        }
        // "numbers?=WHEN" names the moment in the line it prints.
        "numbers?" => eprintln!("[poke] numbers {arg} shown={}", s.tab_numbers.shown()),
        // The row the keys are on in the sidebar, whether the page has them instead, and how many
        // tabs and shelved folders there are.
        "sidebar-keys?" => eprintln!(
            "[poke] sidebar-keys row={:?} focused={:?} page_is_key={} sidebar={} tabs={} kept={}",
            s.sidebar_keys.row(),
            tx.focused(),
            s.b.current().active.is_some_and(|t| engine::page_is_key(t.0)),
            s.sidebar,
            s.b.current().tabs.len(),
            s.b.current().kept.len()
        ),
        // Says the open questions' answers are on screen, as the sidebar does once it has drawn
        // them: a background run's covered window never draws, so nothing else would say so.
        // The wait, the click and the reply to `folders ask` stay the real ones.
        "answers-seen" => {
            let open: Vec<_> = s.agent_rows.desk.folders().collect();
            eprintln!("[poke] answers on screen: {}", open.len());
            for fid in open {
                crate::agent_rows::buttons_in_view(s, fid, true);
            }
        }
        // Presses the first (`reply=yes`) or second answer of every open question, as a click
        // does; after `answers-seen` and the wait it starts.
        "reply" => {
            let open: Vec<_> = s.agent_rows.desk.folders().filter_map(|f| Some((f, s.agent_rows.desk.on(f)?.id))).collect();
            for (fid, id) in open {
                let clock = tx.clock();
                eprintln!("[poke] answered: {}", crate::agent_rows::answer(s, fid, id, arg != "no", clock));
                tx.animated();
            }
        }
        // Real typing into the page, through AppKit: "type-page=hello" (lower-case letters).
        "type-page" => {
            const MAC: &str = "asdfhgzxcv_bqweryt123465=97-80]ou[ip_lj'k;\\,/nm.";
            if let Some(t) = s.b.current().active {
                for ch in arg.chars() {
                    engine::send_key(t.0, MAC.find(ch).map(|i| i as u16).unwrap_or(0), ch, 0, 0);
                }
            }
        }
        // A real click in the middle of the page, through AppKit.
        "click-page" => {
            if let Some(t) = s.b.current().active {
                engine::click_page(t.0);
            }
        }
        // Scrolls the page like a trackpad for SECS (the live perf check, scripts/perf-live.sh).
        "scroll" => {
            if let Some(t) = s.b.current().active {
                engine::drive_scroll(t.0, arg.parse().unwrap_or(6.0));
            }
        }
        // Moves the pointer over the sidebar's tab list, as far as the browser window knows.
        "point" => engine::move_pointer_to(SWIPE_AT),
        // The same with the real cursor (moves the person's cursor once).
        "point-real" => engine::move_real_pointer_to(SWIPE_AT),
        // Swipes sideways over the sidebar like two fingers (DX points a move, then the system's
        // coasting), the pointer left where it is: space_swipe.rs's live check.
        "swipe" => engine::drive_swipe(SWIPE_AT, arg.parse().unwrap_or(-8), false),
        // The same, its coasting arriving half a second late (as a busy main thread delivers it).
        "swipe-late" => engine::drive_swipe(SWIPE_AT, arg.parse().unwrap_or(-8), true),
        // Prints the active Space and where a swipe stands.
        "space?" => eprintln!(
            "[poke] space {} dx={} key_page={} active={:?} on_screen={:?}",
            s.b.current().name,
            s.space_swipe.dx,
            s.b.current().active.is_some_and(|t| engine::page_is_key(t.0)),
            s.b.current().active.map(|t| t.0),
            engine::visible_pages()
        ),
        // Every page window as AppKit has it: (tab, engine flag, on screen, x, child of the window).
        "pages?" => eprintln!("[poke] pages {:?}", engine::page_windows()),
        // Puts the page of Space NAME's active tab on screen behind the engine's back (the stray
        // page a quick run of switches could leave).
        "stray" => {
            if let Some(t) = s.b.spaces.iter().find(|sp| sp.name == arg).and_then(|sp| sp.active) {
                engine::stray_page(t.0);
            }
        }
        // Puts the active tab in a new folder NAME.
        "folder" => {
            let sp = s.b.active_space;
            if let Some(t) = s.b.current().active {
                let _ = s.b.create_folder(sp, arg, lointain_core::Section::Regular, &[t]);
                tx.animated();
            }
        }
        // Prints whether the active tab is kept, its folder and whether that is kept, how many
        // folders wait on the shelf, and what question is on screen.
        "kept?" => {
            let t = s.b.current().active;
            let folder = s.b.active_folder().map(|f| (f.name.clone(), f.section == lointain_core::Section::Kept));
            eprintln!("[poke] kept tab={} folder={folder:?} shelf={} confirm={}", t.is_some_and(|t| s.b.current().is_preserved(t)), s.b.archived_folders.len(), s.confirm.is_some());
        }
        // Prints whether the active tab's page has the keys (its window is key).
        "focus?" => {
            let t = s.b.current().active.map(|t| t.0);
            eprintln!("[poke] focus tab={t:?} page_is_key={}", t.is_some_and(engine::page_is_key));
        }
        // Toggles macOS native Full Screen on Lointain's main browser window (live check only).
        "toggle-fs" => engine::toggle_parent_fullscreen(),
        // Prints parent/HTML5 fullscreen state and traffic-light button visibility.
        "fs?" => {
            let t = s.b.current().active.map(|t| t.0);
            eprintln!("[poke] fs {}", engine::fullscreen_diagnostics(t));
        }
        // Gives macOS's full-screen strip back, as if Lointain had not hidden it (the live check's
        // proof that it can tell).
        "strip-back" => engine::give_strip_back(),
        // The row the browser UI has under the pointer, and who has the keys.
        "hover?" => eprintln!("[poke] hover row={:?} page_is_key={}", s.hovered, s.b.current().active.is_some_and(|t| engine::page_is_key(t.0))),
        // Moves the real cursor to "x;y", points from the browser window's top-left.
        "point-at" => {
            if let Some((x, y)) = arg.split_once(';').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))) {
                engine::move_real_pointer_to((x, y));
            }
        }
        // The real cursor to the screen's top edge, X points from the window's left: what brings the
        // menu bar in full screen. On a Mac with a notch that is above the window.
        "point-top" => {
            if let Ok(x) = arg.parse() {
                engine::move_real_pointer_to_top(x);
            }
        }
        "scheme" => s.engine.send(lointain_engine::Command::SetColorScheme(match arg { "dark" => Some(true), "light" => Some(false), _ => None })),
        "quit" => s.run(lointain_core::commands::Action::Quit, tx),
        // Moves the browser window to "x;y;w;h" (top-left screen points), or prints where it is.
        "frame" => {
            let v: Vec<f64> = arg.split(';').filter_map(|n| n.parse().ok()).collect();
            if let [x, y, w, h] = v.as_slice() {
                engine::set_window_frame([*x, *y, *w, *h]);
            }
            eprintln!("[poke] frame {:?} screens {:?}", engine::window_frame().map(|r| r.map(f64::round)), engine::screen_areas().iter().map(|r| r.map(f64::round)).collect::<Vec<_>>());
        }
        "popup-dock" | "popup-tile" => {
            if let Some(id) = crate::extensions::dock_extensions(s).get(crate::extensions::dock_window(s).offset).map(|e| e.id.clone()) {
                crate::extensions::open_from_dock(s, &id);
                tx.animated();
            }
        }
        "popup" => {
            let id = s.extensions.iter().find(|e| e.page.is_some()).map(|e| e.id.clone());
            if let Some(id) = id {
                crate::extensions::toggle_popup(s, &id);
            }
        }
        "open-ext" => {
            let id = s.extensions.iter().find(|e| e.page.is_some()).map(|e| e.id.clone());
            if let Some(id) = id {
                crate::extensions::open(s, &id);
            }
        }
        "popup-place" => eprintln!("[poke] popup-place {:?} page {:?} state={:?} tabs={}", engine::popover_place().map(|(k, r)| (k, r.map(f64::round))), s.b.current().active.and_then(|t| engine::page_rect(t.0)).map(|r| r.map(f64::round)), s.popover, s.b.tabs.len()),
        "downloads" => {
            for d in &s.downloads {
                eprintln!("[poke] download {:?} {} {}/{} {:?}", d.name, d.path, d.received, d.total, d.state);
            }
        }
        "glass" => crate::appearance::set_transparency(s, if s.config().glass() > 0.0 { "none" } else { "medium" }),
        "front" => engine::activate(),
        // Writes into the page title whether the test extension's marker is in the page; `dump`
        // then prints the title. Proves a content script ran, with no screenshot needed.
        "probe" => {
            if let Some(t) = s.b.current().active {
                engine::eval(
                    t.0,
                    "document.title = (document.getElementById('lointain-hello') ? 'EXTENSION-MARKER:present' : 'EXTENSION-MARKER:absent')",
                );
            }
        }
        "find" => crate::find::open(s, tx),
        "find-next" => {
            if let Some(t) = s.b.current().active {
                s.engine.send(engine::Command::Find { tab: t.0, text: s.find.searched.clone(), forward: true, next: true });
            }
        }
        "go" => s.navigate_active(arg),
        // Live background check for the native click-through drag overlay window: starts or moves a
        // simulated tab drag at window points `x;y`, logs attach state, and tears down cleanly.
        "drag-at" => {
            let v: Vec<f32> = arg.split(';').filter_map(|n| n.parse().ok()).collect();
            if let [x, y] = v.as_slice()
                && let Some(tab) = s.b.current().tabs.last().copied().or(s.b.current().active)
            {
                if s.drag.is_none() {
                    s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(true));
                }
                s.drag = Some(crate::drag::Drag { item: crate::drag::DragItem::Tab(tab), tab, over: None, last: None, at: Some([*x, *y]), grab: [110.0, 17.0] });
                tx.animated();
            }
        }
        "drag-status" => {
            let win = s.drag_window.as_ref().and_then(|w| w.window_number());
            eprintln!("[poke] drag-overlay shown={} attached={} win={win:?} at={:?}", s.drag_overlay_shown, s.drag_overlay_attached, s.drag.and_then(|d| d.at));
        }
        "drag-end" => {
            s.cancel_drag();
            tx.animated();
        }
        // A new tab at this address, as Enter on a typed address in the bar opens one (without
        // the bar, whose window a background run keeps closed).
        "open" => s.open_tab(arg),
        // A new tab at this address beside the active one, as ⌥⌘T and Enter do (split view).
        "split-open" => s.open_in_split(arg),
        "split-flip" => s.shortcut("split.flip", tx),
        // A real click in the middle of the split's other page, through AppKit.
        "click-partner" => {
            if let Some(p) = s.b.active_split().zip(s.b.current().active).and_then(|(sp, a)| sp.partner(a)) {
                engine::click_page(p.0);
            }
        }
        // Where each page of the split is, and which one has the keys.
        "split?" => match s.b.active_split() {
            Some(sp) => eprintln!(
                "[poke] split axis={:?} a={} {:?} b={} {:?} active={:?}",
                sp.axis,
                sp.a.0,
                engine::page_rect(sp.a.0).map(|r| r.map(f64::round)),
                sp.b.0,
                engine::page_rect(sp.b.0).map(|r| r.map(f64::round)),
                s.b.current().active.map(|t| t.0)
            ),
            None => eprintln!("[poke] split none active={:?} {:?}", s.b.current().active.map(|t| t.0), s.b.current().active.and_then(|t| engine::page_rect(t.0)).map(|r| r.map(f64::round))),
        },
        // Space cookie jars (jars.rs), for the live checks: go to a Space by name, move the active
        // tab there as the tab menu does, answer the confirm, run the toast's action, and print
        // what a log can prove (the confirm, the focus, each tab's jar, the toast).
        "space" => {
            if let Some(id) = s.b.spaces.iter().find(|sp| sp.name == arg).map(|sp| sp.id) {
                s.switch_space(id);
                tx.animated();
            }
        }
        "move" => {
            let dst = s.b.spaces.iter().find(|sp| sp.name == arg).map(|sp| sp.id);
            if let (Some(t), Some(dst)) = (s.b.current().active, dst) {
                s.move_tab_to_space_by_id(t, dst);
                tx.animated();
            }
        }
        "select" => {
            if let Ok(n) = arg.parse() {
                s.select(lointain_core::TabId(n));
                tx.animated();
            }
        }
        "cancel" => {
            s.cancel_confirm(tx);
        }
        "accept" => {
            s.accept_confirm(tx);
        }
        "toast-action" => {
            if let Some(a) = s.visible_toast().and_then(|t| t.action.clone()) {
                s.run_toast_action(&a, tx);
            }
        }
        "state?" => {
            let confirm = s.confirm.as_ref().map(|c| match c {
                crate::confirm::SpaceConfirm::MoveBusy { title, why, dst, others, .. } => format!("MoveBusy {:?}", crate::confirm::move_busy_copy(title, why, dst, *others)),
                _ => "other".to_string(),
            });
            eprintln!("[poke] state space={:?} active={:?} confirm={confirm:?} focused={:?} pending_move={} kept={:?}", s.b.current().name, s.b.current().active.map(|t| t.0), tx.focused(), s.pending_move.is_some(), s.held.tabs().iter().map(|t| t.0).collect::<Vec<_>>());
            for t in s.b.tabs.values() {
                let sp = s.b.space(t.space).map(|sp| sp.name.clone()).unwrap_or_default();
                eprintln!("[poke]   tab {} space={sp:?} jar={:?} page_jar={:?} title={:?} url={}", t.id.0, s.b.tab_jar(t.id).map(|j| j.0), s.page_jars.get(&t.id).map(|j| j.map(|j| j.0)), t.title, t.url);
            }
            eprintln!("[poke]   toast={:?}", s.visible_toast().map(|t| (t.message.clone(), t.action.clone())));
        }
        // Words handed to the person's agent as ⌥↵ hands them over (a comma is written %2C).
        "ask" => {
            s.open_bar(crate::state::BarMode::NewTab, tx);
            let words = arg.replace("%2C", ",");
            let mut q = TextEdit::new(&words);
            q.set_selection(words.len(), words.len());
            s.bar.query = q;
            crate::agent_task::ask_from_bar(s, false, tx);
        }
        // Words added to the running task of the Space on screen, as the bar and the card add them.
        "add" => {
            let fid = crate::agent_task::busy_in(s, s.b.active_space);
            eprintln!("[poke] added: {}", fid.is_some_and(|f| crate::agent_task::add(s, f, &arg.replace("%2C", ","))));
        }
        // What the pill is, where its window is, and who has the keys.
        "pill?" => eprintln!("[poke] pill {} key={:?} page_is_key={}", crate::agent_pill::describe(s), s.pills.key, s.b.current().active.is_some_and(|t| engine::page_is_key(t.0))),
        // The crash report's card (`report.rs`): how it stands, opened, written on and sent.
        "report?" => eprintln!("[poke] report {}", crate::report::describe(s)),
        "report-read" => {
            if let Some(c) = &mut s.reports.card {
                c.reading = true;
            }
            tx.animated();
        }
        "report-write" => {
            if let Some(c) = &mut s.reports.card {
                c.note = rune::TextEdit::new(arg);
            }
        }
        "report-send" => crate::report::submit(s, tx),
        // Opens the card, and makes it one line.
        "pill-open" => crate::agent_pill::open(s, tx),
        // Puts it there over the page, as a drag does: "pill-put=300:200", from the page's corner.
        "pill-put" => {
            if let Some((x, y)) = arg.split_once(':').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))) {
                use lointain_core::agent_place::{Across, Down, Place};
                s.pills.place = Some(Place { across: Across::Left, x, down: Down::Top, y });
            }
        }
        "pill-small" => crate::agent_pill::shrink(s, tx),
        // Presses a button of the newest task's folder: stop, again, read, signin, install.
        "task" => {
            let newest = s.tasks.handed.last().map(|h| h.0);
            if let (Some(fid), Some(act)) = (newest, crate::agent_rows::Act::ALL.into_iter().find(|a| a.name() == arg)) {
                crate::agent_rows::press(s, fid, act, tx);
            }
        }
        "tasks?" => {
            for (sp, f) in s.b.spaces.iter().flat_map(|sp| sp.folders.iter().map(move |f| (sp, f))) {
                let Some(t) = f.task.as_deref() else { continue };
                eprintln!(
                    "[poke] task space={:?} folder={:?} running={} stoppable={} outcome={:?} detail={:?} sentence={:?} answer={:?} tabs={:?}",
                    sp.name,
                    f.name,
                    f.agent_running(),
                    crate::agent_task::stoppable(s, f.id),
                    t.outcome,
                    t.detail,
                    t.sentence,
                    t.answer,
                    f.tabs.iter().map(|&id| (id.0, s.b.tab(id).map(|x| x.url.clone()))).collect::<Vec<_>>(),
                );
            }
        }
        "back" => s.run(lointain_core::commands::Action::Back, tx),
        "retry-recovery" => {
            if let Some(t) = s.b.current().active {
                s.retry_recovery(t);
                tx.animated();
            }
        }
        // Runs page JS that copies some text into the title; `dump` prints it.
        "title-from" => {
            if let Some(t) = s.b.current().active {
                engine::eval(t.0, &format!("document.title = 'PAGE:' + (({arg}) || 'none')"));
            }
        }
        // Lets the active tab's page go and makes a new one under the same key in one step
        // (the tightest sleep+wake race, proving `engine::close_tab` detaches the closing page).
        "sleep-wake" => {
            if let Some(t) = s.b.current().active {
                let slept = crate::sleep::let_page_go(s, t);
                s.ensure_engine_tab(t);
                eprintln!("[poke] sleep-wake tab={} slept={} created={}", t.0, slept, s.created.contains(&t));
                tx.animated();
            }
        }
        // Places the active page at "x;y;w;h" directly (window not drawing is fine).
        "place" => {
            let v: Vec<f64> = arg.split(';').filter_map(|n| n.parse().ok()).collect();
            if let (Some(t), [x, y, w, h]) = (s.b.current().active, v.as_slice()) {
                engine::show(Some(t.0), [*x, *y, *w, *h], None);
            }
        }
        "page-rect" => {
            if let Some(t) = s.b.current().active {
                eprintln!("[poke] page-rect {:?}", engine::page_rect(t.0).map(|r| r.map(f64::round)));
            }
        }
        // Real mouse input into the browser window's own UI at window points "x;y" (the sidebar,
        // the Spaces footer, menus), through AppKit, as a hand gives it: a click, a right click,
        // a ⌘-click, a ⇧-click, a double click, and a press dragged on to "x;y;x2;y2".
        "click-ui" | "rclick-ui" | "cmd-click-ui" | "shift-click-ui" | "dclick-ui" | "drag-ui" => {
            let v: Vec<f64> = arg.split(';').filter_map(|n| n.trim().parse().ok()).collect();
            let from = match v.as_slice() {
                [x, y, ..] => (*x, *y),
                _ => return eprintln!("[poke] {name}: want x;y"),
            };
            let to = match v.as_slice() {
                [_, _, x2, y2] => (*x2, *y2),
                _ => from,
            };
            let (button, cmd, shift, clicks) = match name {
                "rclick-ui" => (1, false, false, 1),
                "cmd-click-ui" => (0, true, false, 1),
                "shift-click-ui" => (0, false, true, 1),
                "dclick-ui" => (0, false, false, 2),
                "drag-ui" => (2, false, false, 1),
                _ => (0, false, false, 1),
            };
            engine::ui_mouse(from, to, button, cmd, shift, clicks);
            tx.animated();
        }
        // The live oracle: the model's own invariants (`Browser::check`), at most one overlay
        // modal open, and no page on screen but the active tab and its split partner.
        // A page out of place is judged again half a second later (`check?again`): the frame
        // that makes a new tab active places its page a moment after, so only a page that stays
        // out of place is a fault.
        "check?" | "check?again" => {
            let mut bad = s.b.check();
            let mut stray = Vec::new();
            let modals = [
                ("bar", s.bar.open),
                ("confirm", s.confirm.is_some()),
                ("switcher", s.switcher.is_visible()),
                ("tab_menu", s.tab_menu.is_some()),
                ("page_menu", s.page_menu.is_some()),
            ];
            let open: Vec<&str> = modals.iter().filter(|m| m.1).map(|m| m.0).collect();
            if open.len() > 1 {
                bad.push(format!("modals overlap {open:?}"));
            }
            let active = s.b.current().active;
            let partner = s.b.active_split().zip(active).and_then(|(sp, a)| sp.partner(a));
            let want: Vec<u64> = active.into_iter().chain(partner).map(|t| t.0).collect();
            let shown = engine::visible_pages();
            for k in &shown {
                if !want.contains(k) {
                    stray.push(format!("page {k} on screen but not the active tab or its partner {want:?}"));
                }
            }
            for (k, flag, on_screen, _, _) in engine::page_windows() {
                if on_screen && !flag {
                    stray.push(format!("page {k} window on screen behind the engine's back"));
                }
                if on_screen && !want.contains(&k) {
                    stray.push(format!("page {k} window on screen, wanted {want:?}"));
                }
            }
            if !stray.is_empty() {
                if name == "check?" {
                    eprintln!("[poke] check pending {stray:?}");
                    PLAN.with(|p| {
                        if let Some(plan) = p.borrow_mut().as_mut() {
                            let at = plan.start.elapsed().as_secs_f64() + 0.5;
                            let i = plan.steps.iter().position(|(t, _)| *t < at).unwrap_or(plan.steps.len());
                            plan.steps.insert(i, (at, "check?again".into()));
                        }
                    });
                    if bad.is_empty() {
                        return;
                    }
                } else {
                    bad.extend(stray);
                }
            }
            if bad.is_empty() {
                let order: Vec<u64> = s.b.current().ordered().map(|t| t.0).collect();
                let pinned: Vec<u64> = s.b.current().pinned.iter().map(|t| t.0).collect();
                eprintln!(
                    "[poke] check ok tabs={} spaces={} space={:?} active={:?} shown={shown:?} modal={open:?} order={order:?} pinned={pinned:?} spaces={:?}",
                    s.b.tabs.len(),
                    s.b.spaces.len(),
                    s.b.current().name,
                    active.map(|t| t.0),
                    s.b.spaces.iter().map(|sp| sp.name.as_str()).collect::<Vec<_>>()
                );
            } else {
                eprintln!("[poke] check BAD {bad:?}");
            }
        }
        // Screenshots of the browser window and each page window on screen into
        // $LOINTAIN_SHOTS/NAME-ui.png and NAME-page-K.png (window-server captures, no focus).
        "shot" => {
            let dir = std::env::var("LOINTAIN_SHOTS").unwrap_or_else(|_| "target/break-live/shots".into());
            let _ = std::fs::create_dir_all(&dir);
            let (ui, pages) = engine::window_numbers();
            let mut all: Vec<(String, isize)> = ui.map(|n| (format!("{arg}-ui"), n)).into_iter().collect();
            all.extend(pages.into_iter().map(|(k, n)| (format!("{arg}-page-{k}"), n)));
            for (n, title, f) in engine::visible_windows() {
                if !all.iter().any(|(_, m)| *m == n) {
                    eprintln!("[poke] shot window #{n} {title:?} frame={:?}", f.map(f64::round));
                    all.push((format!("{arg}-win-{n}"), n));
                }
            }
            for (file, n) in all {
                let path = format!("{dir}/{file}.png");
                eprintln!("[poke] shot {path}");
                // sweep: allow, a test-only screenshot that draws nothing
                let _ = std::process::Command::new("/usr/sbin/screencapture").args(["-x", "-o", "-l", &n.to_string(), &path]).spawn();
            }
        }
        // Answers Chromium's "Leave site?" dialog (260x226 points): "cancel" or "leave".
        "click-dialog" => {
            // Or "x;y": any point of the newest dialog window (a JavaScript alert or confirm).
            let xy: Vec<f64> = arg.split(';').filter_map(|n| n.parse().ok()).collect();
            let at = match (arg, xy.as_slice()) {
                (_, [x, y]) => (*x, *y),
                ("leave", _) => (189.0, 196.0),
                _ => (71.0, 196.0),
            };
            eprintln!("[poke] click-dialog {arg} -> window {:?}", engine::click_dialog(at));
        }
        // Planted failure for the break-live harness's own check (scripts/break-live/planted/):
        // the process ends as a crash does.
        "crash-plant" => std::process::abort(),
        // Windows on screen that are neither the browser window, a page, nor one of the app's own
        // overlays: a picker or dialog left behind (break-live REJECTs "extra windows [(").
        "extra-windows?" => {
            let (ui, pages) = engine::window_numbers();
            let extra: Vec<(isize, String, [f64; 4])> = engine::visible_windows()
                .into_iter()
                .filter(|(n, title, _)| Some(*n) != ui && !pages.iter().any(|(_, m)| m == n) && !title.starts_with("Lointain"))
                .map(|(n, t, f)| (n, t, f.map(f64::round)))
                .collect();
            eprintln!("[poke] extra windows {extra:?}");
        }
        "windows" => engine::dump_windows(arg),
        // Opens one of the overlays over the page, or closes them all. The peek, a tab's preview and a
        // link's address show only while Lointain is the active app, which a background run never is:
        // their windows are put where they go, as the app does (a first time makes the window).
        "overlay" => {
            use crate::Overlay as O;
            let Some(tab) = s.b.current().active else { return };
            let peek = crate::sidebar_peek::card_rect(crate::WINDOW.0, crate::WINDOW.1, s.theme.layout.sidebar_width, false).map(f64::from);
            let rects = [(O::Peek, "peek", peek), (O::Hover, "hover", crate::whole_window(s)), (O::Status, "status", crate::whole_window(s))];
            if let Some((o, _, rect)) = rects.into_iter().find(|(_, name, _)| *name == arg) {
                crate::ensure_overlay(s, o, tx);
                _ = o.window(s).is_some_and(|w| crate::overlay::place(&w, Some(rect), true));
                return;
            }
            match arg {
                "nav" => crate::nav_history::open(s, crate::nav_history::NavDirection::Back, [60.0, 8.0, 28.0, 28.0], false, true, tx),
                "preview" => s.open_link_preview(Some(tab), "http://127.0.0.1:9/", false, tx),
                _ => {
                    s.close_nav_history();
                    s.close_link_preview_quiet();
                    for (o, ..) in rects {
                        _ = o.window(s).is_some_and(|w| crate::overlay::place(&w, None, false));
                    }
                }
            }
            tx.animated();
        }
        "overlays?" => {
            for o in crate::Overlay::ALL.into_iter().filter(|o| o.is_child()) {
                let said = o.window(s).and_then(|w| w.window_number()).map_or("none".into(), engine::describe_overlay);
                eprintln!("[poke] overlay {arg} {o:?} {said}");
            }
        }
        "keep-bar" => {
            KEEP_BAR.with(|k| k.set(true));
            engine::keep_popover_open(true);
        }
        "type" => {
            let mut q = TextEdit::new(arg);
            q.set_selection(arg.len(), arg.len());
            s.bar.query = q;
            s.bar.sel = 0;
        }
        "down" => s.bar.sel = (s.bar.sel + 1).min(s.results().len().saturating_sub(1)),
        "enter" => {
            let item = s.results().into_iter().nth(s.bar.sel);
            s.choose(item, false, tx);
        }
        "esc" => s.close_bar(tx),
        "dump" => {
            let r = s.results();
            eprintln!("[poke] bar open={} query={:?} results={}", s.bar.open, s.bar.query.text, r.len());
            for (i, it) in r.iter().take(8).enumerate() {
                eprintln!("[poke]   {}{} {:?} — {}", if i == s.bar.sel { ">" } else { " " }, i, it.kind, it.title);
            }
            eprintln!("[poke] tabs={} active={:?} first_frame_ms={:?}", s.b.tabs.len(), s.b.current().active, s.bar.first_frame_ms);
            eprintln!("[poke] transparency={:?} space colour={:?}", s.config().transparency, s.b.current().color(&s.theme));
            eprintln!("[poke] sidebar={} keys: bar={:?} sidebar={:?} binds={}", s.sidebar, s.keymap().hint("bar.open"), s.keymap().hint("sidebar.toggle"), s.keymap().binds.len());
            eprintln!("[poke] find mode={} searched={:?} found={:?}", s.bar.mode == crate::state::BarMode::Find, s.find.searched, s.find.found);
            if let Some(t) = s.b.active_tab() {
                eprintln!("[poke] active title={:?} url={}", t.title, t.url);
                eprintln!("[poke] secure={:?} pending={:?} failed={}", s.secure.get(&t.id), s.pending.get(&t.id), s.is_failed(t.id));
                if let Some(rec) = s.recovery.get(&t.id) {
                    eprintln!("[poke] recovery kind={:?} heading={:?} retrying={}", rec.kind, rec.heading(), rec.retrying);
                } else {
                    eprintln!("[poke] recovery none");
                }
            }
        }
        // Its own line in the log is all it is for: a script waits for it (check-live-focus.sh).
        "plan-end" => {}
        _ => eprintln!("[poke] unknown step {step:?}"),
    }
}

/// Where the live swipe checks put the pointer: over the sidebar's tab list (window points).
const SWIPE_AT: (f64, f64) = (120.0, 330.0);
