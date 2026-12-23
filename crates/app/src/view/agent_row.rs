//! What an agent's folder shows under its name (`agent_rows.rs`): the step or the question of a
//! run that is going, or what a handed-back run found, with its two buttons.

use std::time::Duration;

use lointain_core::{Folder, FolderId, Section};
use rune::{Cursor, El, Tx, col, icon, row, text};

use crate::agent_rows::{self, Running};
use crate::icons;
use crate::look::Look;
use crate::state::State;

/// The column the lines start on: under the folder's name, where its tabs' icons are too.
const INDENT: f32 = 52.0;
/// Enough lines for the longest question and the longest sentence, whole: nobody is asked to
/// answer words they cannot read.
const QUESTION_LINES: usize = 8;
const RESULT_LINES: usize = 10;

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

/// One answer button. Lit by the sidebar's keys when they are on it.
fn pill(s: &State, l: &Look, key: String, label: String, word: String, cap: Option<String>, main: bool, on_keys: bool, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let tone = l.command_tone();
    let mut pill = row()
        .key(key)
        .role("button")
        .focusable(true)
        .press_on_return()
        .label(label)
        .h(22.0)
        .min_w(0.0)
        .px(8.0)
        .gap(5.0)
        .center()
        .radius(7.0)
        .fill(if main { tone.fill } else { l.ink.alpha(if l.dark { 0.07 } else { 0.045 }) })
        .border(1.0, if main { tone.border } else { l.ink.alpha(0.0) })
        .hover_fill(if main { tone.row_fill } else { l.ink.alpha(0.11) })
        .cursor(if s.drag.is_some() { Cursor::Grabbing } else { Cursor::Pointer })
        .on_press(press)
        .child(text(word).font(l.font(11.5, if main { 600.0 } else { 500.0 })).color(if main { l.ink } else { l.muted }).min_w(0.0).truncate());
    if let Some(cap) = cap.filter(|c| !c.is_empty()) {
        pill = pill.child(text(cap).font(l.font(10.5, 500.0)).color(l.muted).shrink_by(0.0));
    }
    if on_keys {
        pill = lointain_ui::sidebar::keys_on(pill, l, main);
    }
    pill
}

/// A line of words under the folder's name, at most `lines` long.
fn words(l: &Look, key: String, line: String, strong: bool, lines: usize) -> El {
    let t = text(line.clone()).key(key).label(line).font(l.font(11.5, 440.0)).color(if strong { l.ink.alpha(0.86) } else { l.muted }).w_full();
    // An address has nowhere to break: it breaks where the column ends rather than run past it.
    if lines == 1 { t.truncate() } else { t.wrap().wrap_anywhere().max_lines(lines) }
}

/// Everything under an agent folder's header; `None` for a folder with no run to speak of.
pub fn under(s: &State, l: &Look, f: &Folder, run: Option<Running>) -> Option<El> {
    let fid = f.id;
    let block = col().key(format!("folder-run-{}", fid.0)).w_full().pl(INDENT).pr(6.0).pt(1.0).pb(6.0).gap(6.0);
    // Two long labels stand one under the other: a button cut off by the sidebar's edge is one
    // nobody can press.
    let buttons = |first: El, second: El| row().w_full().flex_wrap().gap(6.0).center_y().child(first).child(second);
    let keys = |first: bool| s.sidebar_keys.on_button(fid, first);
    if let Some((line, said)) = agent_rows::handed_back(f) {
        let name = &f.name;
        let caps = agent_rows::folder_keys(s, fid);
        let keep = pill(s, l, format!("folder-keep-{}", fid.0), format!("Keep “{name}”"), "Keep".into(), caps.as_ref().map(|c| c.0.clone()), true, keys(true), move |s, tx| {
            s.convert_folder(fid, Section::Kept);
            tx.animated();
        });
        let let_go = pill(s, l, format!("folder-let-go-{}", fid.0), format!("Let go of “{name}”"), "Let go".into(), caps.map(|c| c.1), false, keys(false), move |s, tx| {
            s.let_go_folder(fid);
            tx.animated();
        });
        return Some(block.child(words(l, format!("folder-result-{}", fid.0), line, said, RESULT_LINES)).child(buttons(keep, let_go)));
    }
    let run = run?;
    let Some(q) = run.question else {
        return Some(block.child(words(l, format!("folder-say-{}", fid.0), run.line, run.said, 1)));
    };
    let id = q.id;
    let answer = move |yes: bool| {
        move |s: &mut State, tx: &mut Tx| {
            let clock = tx.clock();
            if agent_rows::answer(s, fid, id, yes, clock) {
                tx.animated();
            }
        }
    };
    let yes = pill(s, l, format!("folder-yes-{}", fid.0), format!("Answer {}: {}", q.line, q.yes), q.yes, None, true, keys(true), answer(true));
    let no = pill(s, l, format!("folder-no-{}", fid.0), format!("Answer {}: {}", q.line, q.no), q.no, None, false, keys(false), answer(false));
    Some(block.child(words(l, format!("folder-question-{}", fid.0), q.line, true, QUESTION_LINES)).child(buttons(yes, no)))
}
