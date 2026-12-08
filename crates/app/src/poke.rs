//! Dev and test hook: `LOINTAIN_POKE="6:bar,7.5:type=wiki,9:down,10:enter"` drives the running
//! app through the same code paths a key press takes, at seconds after start. macOS will not
//! let scripts send real keystrokes without accessibility rights, so live checks use this.
//! Every step prints `[poke] …` to stderr. Unset, it does nothing.

use std::cell::RefCell;
use std::time::Instant;

use lointain_engine as engine;
use rune::{TextEdit, Tx};

use crate::state::State;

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
        std::env::var("LOINTAIN_POKE").ok().filter(|v| !v.is_empty()).map(|v| Plan { start: Instant::now(), steps: parse(&v) })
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
    let due: Vec<String> = PLAN.with(|p| {
        let mut p = p.borrow_mut();
        let Some(plan) = p.as_mut() else { return Vec::new() };
        let now = plan.start.elapsed().as_secs_f64();
        let mut due = Vec::new();
        while plan.steps.last().is_some_and(|(t, _)| *t <= now) {
            due.push(plan.steps.pop().unwrap().1);
        }
        if plan.steps.is_empty() && due.is_empty() {
            *p = None;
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
    use engine::Shortcut as K;
    let (name, arg) = step.split_once('=').unwrap_or((step, ""));
    match name {
        "bar" => s.open_bar(crate::state::BarMode::NewTab, tx),
        "toggle-bar" => s.shortcut(K::CommandBar, tx),
        "edit" => s.shortcut(K::EditUrl, tx),
        "close" => s.shortcut(K::CloseTab, tx),
        "reopen" => s.shortcut(K::ReopenTab, tx),
        "next-tab" => s.shortcut(K::NextTab, tx),
        "next-space" => s.shortcut(K::NextSpace, tx),
        "sidebar" => s.shortcut(K::ToggleSidebar, tx),
        "theme" => s.next_theme(),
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
                engine::find(t.0, &s.find.searched, true, true);
            }
        }
        "go" => s.navigate_active(arg),
        "back" => s.run(lointain_core::commands::Action::Back, tx),
        // Runs page JS that copies some text into the title; `dump` prints it.
        "title-from" => {
            if let Some(t) = s.b.current().active {
                engine::eval(t.0, &format!("document.title = 'PAGE:' + (({arg}) || 'none')"));
            }
        }
        // Places the active page at "x;y;w;h" directly (window not drawing is fine).
        "place" => {
            let v: Vec<f64> = arg.split(';').filter_map(|n| n.parse().ok()).collect();
            if let (Some(t), [x, y, w, h]) = (s.b.current().active, v.as_slice()) {
                engine::show(Some(t.0), [*x, *y, *w, *h]);
            }
        }
        "page-rect" => {
            if let Some(t) = s.b.current().active {
                eprintln!("[poke] page-rect {:?}", engine::page_rect(t.0).map(|r| r.map(f64::round)));
            }
        }
        "windows" => engine::dump_windows(arg),
        "keep-bar" => KEEP_BAR.with(|k| k.set(true)),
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
            eprintln!("[poke] theme={:?} config.theme={:?}", s.theme.name, s.config.theme);
            eprintln!("[poke] find mode={} searched={:?} found={:?}", s.bar.mode == crate::state::BarMode::Find, s.find.searched, s.find.found);
            if let Some(t) = s.b.active_tab() {
                eprintln!("[poke] active title={:?} url={}", t.title, t.url);
                eprintln!("[poke] secure={:?} pending={:?} failed={}", s.secure.get(&t.id), s.pending.get(&t.id), s.failed.contains(&t.id));
            }
        }
        _ => eprintln!("[poke] unknown step {step:?}"),
    }
}
