//! The whole answer of a task's run, over the page: what was asked, what the agent answered, and
//! Copy. It is one of the confirm layer's popups (`SpaceConfirm::Answer`), so Escape, a click
//! outside and the keys behave as theirs do. The agent's words are drawn as plain text under
//! its mark, never as links or markup.

use crate::look::Text;
use lointain_core::FolderId;
use lointain_ui::button::Button;
use rune::{Cx, El, ScrollSpec, Transition, Tx, col, el, row, spacer, text};

use crate::confirm::palette;
use crate::icons;
use crate::look::{Edges, Look};
use crate::state::State;

pub fn view(s: &State, cx: &mut Cx<State>, fid: FolderId) -> El {
    let found = s.b.folder_space(fid).and_then(|sp| s.b.space(sp)).and_then(|sp| sp.folder(fid).map(|f| (sp, f)));
    let name = found.and_then(|(_, f)| crate::agent_task::ran(f)).unwrap_or_else(|| crate::agent_task::agent(s)).name();
    let Some((sp, t)) = found.and_then(|(sp, f)| f.task.as_deref().map(|t| (sp, t))) else { return el().w_full().h_full() };
    let reduced_motion = cx.system_reduced_motion();
    cx.reduced_motion(reduced_motion);
    let l = Look::new(&s.theme, sp.color(&s.theme));
    let pal = palette(&l);
    let (win_w, win_h) = cx.window_size();
    let card_w = (win_w - 32.0).clamp(280.0, 560.0);
    // Header, the task, the label and the buttons take about this much around the answer.
    let body_h = (win_h - 250.0).clamp(96.0, 420.0);

    let header = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .child(row().size(32.0, 32.0).center().radius(9.0).fill(pal.tile_bg).shrink_by(0.0).child(icons::agent_el(&l, name, 17.0)))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text("Answer").key("answer-title").font(l.font(Text::Title, 620.0)).color(pal.ink).truncate().w_full())
                .child(text(format!("In {}", sp.name)).font(l.font(Text::Note, 450.0)).color(pal.muted).truncate().w_full()),
        );
    let asked = col()
        .w_full()
        .gap(2.0)
        .child(text("You asked").font(l.font(Text::Note, 600.0)).color(pal.muted))
        .child(text(t.words.clone()).key("answer-task").font(l.font(Text::Detail, 440.0).lh(l.tall(18.0))).color(pal.ink).wrap().wrap_anywhere().max_lines(3).w_full());
    // A list's dashes are drawn as points; Copy keeps the words as they came.
    let answer = crate::agent_task::answer_text(t).lines().map(|line| line.strip_prefix("- ").map_or_else(|| line.to_string(), |item| format!("•  {item}"))).collect::<Vec<_>>().join("\n");
    let said = col()
        .w_full()
        .gap(4.0)
        .child(text("Your agent answered").font(l.font(Text::Note, 600.0)).color(pal.muted))
        .child(
            col()
                .key("answer-scroll")
                .w_full()
                .max_h(body_h)
                .scroll(ScrollSpec::default())
                .focusable(true)
                .label("Your agent’s answer")
                // The rule marks the words as the agent's, as quotes do on the row.
                .px(12.0)
                .py(2.0)
                .border_sides([0.0, 0.0, 0.0, 2.0], l.input)
                .child(text(answer).key("answer-text").font(l.font(Text::Body, 440.0).lh(l.tall(20.0))).color(pal.ink).wrap().wrap_anywhere().w_full().selectable(true)),
        );
    let close = Button::new(&l, "Close").press(|s: &mut State, tx: &mut Tx| {
        s.cancel_confirm(tx);
    }).key("confirm-cancel").tab_always(true);
    let copy = Button::new(&l, "Copy answer").primary().press(move |s: &mut State, tx: &mut Tx| s.copy_answer(fid, tx)).key("answer-copy").tab_always(true);

    let dialog = col()
        .key("confirm-dialog")
        .role("dialog")
        .label("Your agent’s answer")
        .w(card_w)
        .px(18.0)
        .py(18.0)
        .gap(12.0)
        .radius(15.0)
        // Solid: this card is read, and the sidebar's words behind it showed through.
        .fill(pal.bg.alpha(1.0))
        .edge(pal.border)
        .shade(pal.shadow)
        .on_press(|_: &mut State| {})
        .child(header)
        .child(asked)
        .child(said)
        .child(row().key("confirm-actions").w_full().gap(8.0).center_y().child(spacer()).child(close).child(copy));

    col()
        .key("confirm-scrim")
        // Asked for: there at once and gone at once, as `Dialog::over` is.
        .transition(Transition::none())
        .instant_entrances()
        .w_full()
        .h_full()
        .center()
        .fill(pal.scrim)
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.cancel_confirm(tx);
        })
        .child(dialog)
}
