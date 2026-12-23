//! The whole answer of a task's run, over the page: what was asked, what the agent answered, and
//! Copy. It is one of the confirm layer's popups (`SpaceConfirm::Answer`), so Escape, a click
//! outside and the keys behave as theirs do. The agent's words are drawn as plain text under
//! its name, never as links or markup.

use lointain_core::claude_code::NAME;
use lointain_core::FolderId;
use rune::{Color, Cursor, Cx, El, ScrollSpec, Transition, Tx, col, el, icon, row, spacer, text};

use crate::confirm::palette;
use crate::icons;
use crate::look::{Edges, Look};
use crate::state::State;

pub fn view(s: &State, cx: &mut Cx<State>, fid: FolderId) -> El {
    let found = s.b.folder_space(fid).and_then(|sp| s.b.space(sp)).and_then(|sp| sp.folder(fid).map(|f| (sp, f)));
    let Some((sp, t)) = found.and_then(|(sp, f)| f.task.as_deref().map(|t| (sp, t))) else { return el().w_full().h_full() };
    let reduced_motion = cx.system_reduced_motion();
    cx.reduced_motion(reduced_motion);
    let l = Look::new(&s.theme, sp.color(&s.theme));
    let pal = palette(l.dark);
    let (win_w, win_h) = cx.window_size();
    let card_w = (win_w - 32.0).clamp(280.0, 560.0);
    // Header, the task, the label and the buttons take about this much around the answer.
    let body_h = (win_h - 250.0).clamp(96.0, 420.0);

    let header = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .child(row().size(32.0, 32.0).center().radius(9.0).fill(pal.tile_bg).shrink_by(0.0).child(icon(&icons::SPARK, 15.0).color(l.command_tone().ink)))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text("Answer").key("answer-title").font(l.font(14.0, 620.0)).color(pal.ink).truncate().w_full())
                .child(text(format!("In {}", sp.name)).font(l.font(11.5, 450.0)).color(pal.muted).truncate().w_full()),
        );
    let asked = col()
        .w_full()
        .gap(2.0)
        .child(text("You asked").font(l.font(11.0, 600.0)).color(pal.muted))
        .child(text(t.words.clone()).key("answer-task").font(l.font(12.5, 440.0).lh(18.0)).color(pal.ink).wrap().wrap_anywhere().max_lines(3).w_full());
    // A list's dashes are drawn as points; Copy keeps the words as they came.
    let answer = crate::agent_task::answer_text(t).lines().map(|line| line.strip_prefix("- ").map_or_else(|| line.to_string(), |item| format!("•  {item}"))).collect::<Vec<_>>().join("\n");
    let said = col()
        .w_full()
        .gap(4.0)
        .child(text(format!("{NAME} answered")).font(l.font(11.0, 600.0)).color(pal.muted))
        .child(
            col()
                .key("answer-scroll")
                .w_full()
                .max_h(body_h)
                .scroll(ScrollSpec::default())
                .focusable(true)
                .label(format!("{NAME}’s answer"))
                // The rule marks the words as the agent's, as quotes do on the row.
                .px(12.0)
                .py(2.0)
                .border_sides([0.0, 0.0, 0.0, 2.0], l.accent.alpha(0.5))
                .child(text(answer).key("answer-text").font(l.font(13.5, 440.0).lh(20.0)).color(pal.ink).wrap().wrap_anywhere().w_full().selectable(true)),
        );
    let button = |key: &'static str, label: &'static str, fill: Color, hover: Color, ink: Color| {
        row()
            .key(key)
            .role("button")
            .label(label)
            .h(32.0)
            .px(15.0)
            .center()
            .radius(8.0)
            .fill(fill)
            .hover_fill(hover)
            .cursor(Cursor::Pointer)
            .focusable(true)
            .press_on_return()
            .tab_always(true)
            .child(text(label).font(l.font(12.5, 560.0)).color(ink))
    };
    let close = button("confirm-cancel", "Close", pal.cancel_fill, pal.cancel_hover, pal.ink).on_press(|s: &mut State, tx: &mut Tx| {
        s.cancel_confirm(tx);
    });
    let copy = button("answer-copy", "Copy answer", pal.accent_bg, pal.accent_hover, pal.accent_fg).on_press(move |s: &mut State, tx: &mut Tx| s.copy_answer(fid, tx));

    let dialog = col()
        .key("confirm-dialog")
        .role("dialog")
        .label(format!("{NAME}’s answer"))
        .w(card_w)
        .px(18.0)
        .py(18.0)
        .gap(12.0)
        .radius(15.0)
        // Solid: this card is read, and the sidebar's words behind it showed through.
        .fill(pal.bg.alpha(1.0))
        .edge((1.0, pal.border))
        .shade(Some(pal.shadow))
        .transition(if reduced_motion { Transition::none() } else { Transition::opacity() })
        .on_press(|_: &mut State| {})
        .child(header)
        .child(asked)
        .child(said)
        .child(row().key("confirm-actions").w_full().gap(8.0).center_y().child(spacer()).child(close).child(copy));

    col()
        .key("confirm-scrim")
        .w_full()
        .h_full()
        .center()
        .fill(pal.scrim)
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.cancel_confirm(tx);
        })
        .child(dialog)
}
