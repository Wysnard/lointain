//! What an agent's folder shows under its name (`agent_rows.rs`): the step or the question of a
//! run that is going, or what a handed-back run found, with its two buttons.

use std::time::Duration;

use lointain_core::agent_task::Outcome;
use lointain_core::{Folder, FolderId, Section};
use rune::{Cursor, El, Tx, col, icon, row, text};

use crate::agent_rows::{self, Act, Running};
use crate::icons;
use crate::look::Look;
use crate::state::State;

/// The agent's name, cleaned as its other words are.
fn name(f: &Folder) -> String {
    f.owner.as_ref().map(|o| lointain_core::agent_row::agent_text(&o.agent, lointain_core::model::MAX_AGENT_NAME)).unwrap_or_default()
}

/// The column the lines start on: under the folder's name, where its tabs' icons are too.
const INDENT: f32 = 52.0;

/// What the header carries at its end: the time and the spark while a run goes, a check once it
/// is handed back.
pub fn mark(l: &Look, fid: FolderId, f: &Folder, run: Option<&Running>) -> Option<El> {
    let o = f.owner.as_ref()?;
    let base = row().key(format!("folder-agent-{}", fid.0)).gap(5.0).center_y().shrink_by(0.0);
    if o.done {
        return Some(base.label(format!("Handed back: {}", o.agent)).child(icon(&icons::CHECK, 11.0).color(l.command_tone().ink).shrink_by(0.0)));
    }
    let time = run.map(|r| r.time.clone());
    let label = match &time {
        Some(t) => format!("Agent working: {}, {t}", o.agent),
        None => format!("Agent working: {}", o.agent),
    };
    let mut base = base.label(label);
    if let Some(t) = time {
        base = base.child(
            text(t)
                .key(format!("folder-clock-{}", fid.0))
                .font(l.font(11.0, 450.0).features("'tnum' 1"))
                .color(l.muted)
                .shrink_by(0.0)
                // The clock ticks only while someone can see it.
                .on_visible(move |s: &mut State, on: bool, tx: &mut Tx| {
                    agent_rows::clock_in_view(s, fid, on);
                    tx.live_only();
                    tx.wake_after(Duration::ZERO);
                }),
        );
    }
    Some(base.child(icon(&icons::SPARK, 11.0).color(l.command_tone().ink).shrink_by(0.0)))
}

/// What a button looks like. Lointain's own two (Keep, Let go) have its accent on the careful
/// one. The agent's two answers are words it chose, so they look alike and carry no accent:
/// nothing on them reads as Lointain's own, or as the one Lointain would press.
#[derive(Clone, Copy, PartialEq)]
enum Pill {
    Main,
    Quiet,
    Agents,
    /// A step of Lointain's on a task from the bar (Stop, Read answer, Run again).
    Step,
}

/// One button, its label whole however wide its letters are. Lit by the sidebar's keys when
/// they are on it.
fn pill(s: &State, l: &Look, key: String, label: String, word: String, cap: Option<String>, kind: Pill, on_keys: bool, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let tone = l.command_tone();
    let main = kind == Pill::Main;
    let (fill, hover, border) = match kind {
        Pill::Main => (tone.fill, tone.row_fill, tone.border),
        Pill::Quiet => (l.ink.alpha(if l.dark { 0.07 } else { 0.045 }), l.ink.alpha(0.11), l.ink.alpha(0.0)),
        // Solid and centred, as buttons are: an outlined box reads as a field to type in.
        Pill::Agents => (l.ink.alpha(if l.dark { 0.14 } else { 0.085 }), l.ink.alpha(if l.dark { 0.22 } else { 0.14 }), l.ink.alpha(0.0)),
        Pill::Step => (l.ink.alpha(if l.dark { 0.10 } else { 0.06 }), l.ink.alpha(if l.dark { 0.18 } else { 0.11 }), l.ink.alpha(0.0)),
    };
    let mut words = text(word).font(l.font(11.5, if kind == Pill::Quiet { 500.0 } else { 600.0 })).color(if kind == Pill::Quiet { l.muted } else { l.ink }).min_w(0.0);
    if kind == Pill::Agents {
        words = words.wrap().wrap_anywhere().w_full().align(rune::Align::Center);
    }
    let mut pill = row()
        .key(key)
        .role("button")
        .focusable(true)
        .press_on_return()
        .label(label)
        .min_h(if kind == Pill::Agents { 26.0 } else { 22.0 })
        .min_w(0.0)
        .px(8.0)
        .py(3.0)
        .gap(5.0)
        .center()
        .radius(7.0)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(hover)
        .cursor(if s.drag.is_some() { Cursor::Grabbing } else { Cursor::Pointer })
        .on_press(press)
        .child(words);
    // An answer is as wide as the column, so its label wraps inside it.
    if kind == Pill::Agents {
        pill = pill.w_full();
    }
    if let Some(cap) = cap.filter(|c| !c.is_empty()) {
        pill = pill.child(text(cap).font(l.font(10.5, 500.0)).color(l.muted).shrink_by(0.0));
    }
    if on_keys {
        pill = lointain_ui::sidebar::keys_on(pill, l, main);
    }
    pill
}

/// A line of words under the folder's name, at most `lines` long.
fn words(l: &Look, key: String, line: String, strong: bool) -> El {
    let t = text(line.clone()).key(key).label(line).font(l.font(11.5, 440.0)).color(if strong { l.ink.alpha(0.86) } else { l.muted }).w_full();
    // An address has nowhere to break: it breaks where the column ends rather than run past it.
    t.wrap().wrap_anywhere()
}

/// The buttons of a task from the bar, one under another; `None` when it has none.
fn steps(s: &State, l: &Look, f: &Folder) -> Option<El> {
    let fid = f.id;
    let acts = agent_rows::actions(s, f);
    if acts.is_empty() {
        return None;
    }
    let mut list = col().w_full().gap(4.0);
    for act in acts {
        let on_keys = s.sidebar_keys.on_act(fid, act);
        let label = match act {
            Act::Stop => format!("Stop “{}”", f.name),
            Act::Read => format!("Read the answer for “{}”", f.name),
            Act::Again => format!("Run “{}” again", f.name),
            Act::SignIn | Act::Install => act.words().to_string(),
        };
        let mut b = pill(s, l, format!("folder-act-{}-{}", act.name(), fid.0), label, act.words().into(), None, Pill::Step, on_keys, move |s, tx| {
            agent_rows::press(s, fid, act, tx);
        })
        .w_full();
        if !agent_rows::buttons_look_ready(s, fid) {
            b = b.opacity(0.45);
        }
        list = list.child(b);
    }
    Some(list)
}

/// Why a task from the bar has no answer, in Lointain's own words, then the one thing to do, then
/// what Claude Code itself said where that helps.
fn ended(l: &Look, f: &Folder) -> Option<El> {
    let t = f.task.as_deref()?;
    let outcome = t.outcome.or_else(|| t.sentence.is_none().then_some(Outcome::Stopped))?;
    let fid = f.id.0;
    let name = name(f);
    let mut out = col()
        .w_full()
        .gap(3.0)
        .child(words(l, format!("folder-result-{fid}"), outcome.line(&name), true).font(l.font(11.5, 620.0)))
        .child(words(l, format!("folder-next-{fid}"), outcome.next().into(), false));
    if let Some(d) = t.detail.as_ref().filter(|_| matches!(outcome, Outcome::Failed | Outcome::PlanLimit | Outcome::Crashed)) {
        out = out.child(words(l, format!("folder-detail-{fid}"), lointain_core::agent_row::quoted(&name, "", d), false).max_lines(3));
    }
    Some(out)
}

/// Everything under an agent folder's header; `None` for a folder with no run to speak of.
pub fn under(s: &State, l: &Look, f: &Folder, run: Option<Running>) -> Option<El> {
    let fid = f.id;
    let block = col().key(format!("folder-run-{}", fid.0)).w_full().pl(INDENT).pr(6.0).pt(1.0).pb(6.0).gap(6.0);
    let buttons = |first: El, second: El| row().w_full().gap(6.0).center_y().child(first).child(second);
    if let Some((line, said)) = agent_rows::handed_back(f) {
        let name = &f.name;
        let caps = agent_rows::folder_keys(s, fid);
        let keys = |first: bool| s.sidebar_keys.on_button(fid, first);
        // They may have come up under a press meant for an answer: until they count, they look it.
        let ready = |b: El| if agent_rows::buttons_look_ready(s, fid) { b } else { b.opacity(0.45) };
        let keep = pill(s, l, format!("folder-keep-{}", fid.0), format!("Keep “{name}”"), "Keep".into(), caps.as_ref().map(|c| c.0.clone()), Pill::Main, keys(true), move |s, tx| {
            if !agent_rows::buttons_ready(s, fid, tx.clock()) {
                return;
            }
            s.convert_folder(fid, Section::Kept);
            tx.animated();
        });
        let let_go = pill(s, l, format!("folder-let-go-{}", fid.0), format!("Let go of “{name}”"), "Let go".into(), caps.map(|c| c.1), Pill::Quiet, keys(false), move |s, tx| {
            if !agent_rows::buttons_ready(s, fid, tx.clock()) {
                return;
            }
            s.let_go_folder(fid);
            tx.animated();
        });
        let block = match f.task.is_some().then(|| ended(l, f)).flatten() {
            Some(why) => block.child(why),
            None => block.child(words(l, format!("folder-result-{}", fid.0), line, said)),
        };
        let block = match steps(s, l, f) {
            Some(steps) => block.child(steps),
            None => block,
        };
        return Some(block.child(buttons(ready(keep), ready(let_go))));
    }
    // A kept folder keeps its task's answer: one button to read it, while it is open.
    if f.owner.is_none() {
        return steps(s, l, f).map(|steps| block.child(steps));
    }
    let run = run?;
    let Some(q) = run.question else {
        // What the person pressed, marked as Lointain's: a check no agent's line carries.
        if run.answered {
            let line = words(l, format!("folder-say-{}", fid.0), run.line, false);
            let check = icon(&icons::CHECK, 11.0).color(l.command_tone().ink).shrink_by(0.0);
            // The check follows the words, so they start on the column every line does.
            let block = block.child(row().w_full().gap(5.0).center_y().child(line.grow(1.0).min_w(0.0)).child(check));
            return Some(match steps(s, l, f) {
                Some(steps) => block.child(steps),
                None => block,
            });
        }
        let block = block.child(words(l, format!("folder-say-{}", fid.0), run.line, run.said));
        return Some(match steps(s, l, f) {
            Some(steps) => block.child(steps),
            None => block,
        });
    };
    let id = q.id;
    let keys = |first: bool| s.sidebar_keys.on_answer(fid, id, first);
    let answer = move |yes: bool| {
        move |s: &mut State, tx: &mut Tx| {
            let clock = tx.clock();
            if agent_rows::answer(s, fid, id, yes, clock) {
                tx.animated();
            }
        }
    };
    // Not yet: a press now does nothing, and they look it.
    let ready = |b: El| if q.armed { b } else { b.opacity(0.45) };
    let note = text(format!("Your answer goes to {} only.", name(f)))
        .key(format!("folder-note-{}", fid.0))
        .font(l.font(10.5, 440.0))
        .color(l.muted)
        .w_full()
        .wrap();
    let yes = pill(s, l, format!("folder-yes-{}", fid.0), format!("Answer {}: {}", q.line, q.yes), q.yes, None, Pill::Agents, keys(true), answer(true));
    let no = pill(s, l, format!("folder-no-{}", fid.0), format!("Answer {}: {}", q.line, q.no), q.no, None, Pill::Agents, keys(false), answer(false));
    // The agent's two answers stand one under the other, alike and the same width: its labels may
    // be long, and a button cut off by the sidebar's edge is one nobody can read.
    let block = block.child(words(l, format!("folder-question-{}", fid.0), q.line, true)).child(note).child(col().w_full().gap(4.0).child(ready(yes)).child(ready(no).on_visible(move |s: &mut State, on: bool, tx: &mut Tx| {
        // The wait before a press counts starts once both answers can be seen.
        agent_rows::buttons_in_view(s, fid, on);
        tx.live_only();
        tx.wake_after(Duration::ZERO);
    })));
    Some(match steps(s, l, f) {
        // Set apart: it ends the whole task, not the question.
        Some(steps) => block.child(steps.pt(4.0)),
        None => block,
    })
}
