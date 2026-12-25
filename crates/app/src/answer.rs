//! The whole answer of a task's run, over the page: what was asked, what the agent answered, and
//! Copy. It is one of the confirm layer's popups (`SpaceConfirm::Answer`), so Escape, a click
//! outside and the keys behave as theirs do. The agent's words are drawn as plain text under
//! its name, never as links or markup.

use lointain_core::claude_code::NAME;
use lointain_core::FolderId;
use lointain_ui::button::Button;
use rune::{Cx, El, ScrollSpec, Transition, Tx, col, el, icon, row, spacer, text};

use crate::confirm::palette;
use crate::icons;
use crate::look::{Edges, Look};
use crate::state::State;

pub fn conversation(s: &State, l: &Look, tab: lointain_core::TabId) -> El {
    use crate::{agent_rows, agent_task};
    use lointain_ui::field::Field;
    let page = col().key(format!("conversation-{}", tab.0)).w_full().h_full().min_w(0.0).grow(1.0)
        .radius(s.theme.radius.page).fill(l.page).edge(l.border_page).px(22.0).py(18.0).gap(16.0);
    let Some((&fid, c, f, task)) = s.tasks.chats.iter().find_map(|(fid,c)| {
        let f = s.b.current().folder(*fid)?;
        (c.tab == tab).then_some((fid,c,f,f.task.as_deref()?))
    }) else { return page.child(text("Conversation closed. Start another from the command bar.").color(l.ink).wrap()); };
    let run = agent_rows::running(s, f);
    let status = if run.as_ref().is_some_and(|r| r.question.is_some()) { "Needs you" }
        else if run.is_some() { "Working" } else if task.outcome.is_some() { "Stopped" } else { "Answered" };
    let status = run.as_ref().map_or_else(|| status.to_owned(), |r| format!("{status} · {}", r.time));
    let header = row().w_full().center_y().gap(10.0)
        .child(icon(&icons::SPARK, 18.0).color(l.command_tone().ink))
        .child(col().grow(1.0).min_w(0.0).gap(2.0)
            .child(text(NAME).font(l.font(15.0,620.0)).color(l.ink))
            .child(text(format!("{} · Web tabs in {}",status,s.b.current().name)).font(l.font(12.0,460.0)).color(l.muted).truncate().w_full()));
    let target = c.previous;
    let header = if let Some(other) = target.filter(|&id| s.b.tab(id).is_some_and(|t| t.space == c.space && t.open) && s.b.current().split_of(id).is_none() ) {
        let split = s.b.current().split_of(tab).is_some();
        header.child(Button::new(l,if split { "Show tab" } else { "Split view" }).small().press(move |s: &mut State, tx| {
            if split {
                if s.b.replace_in_split(tab, other).is_ok() { s.select(other); }
            } else {
                s.select(tab);
                s.split_with(other, lointain_core::Side::Right);
            }
            tx.animated();
        }).key(format!("chat-split-{}",fid.0)))
    } else { header };
    let label = |words: &str| text(words.to_owned()).font(l.font(12.0,620.0)).color(l.muted);
    let message = |words: String| text(words).font(l.font(15.0,440.0).lh(23.0)).color(l.ink).wrap().wrap_anywhere().w_full().selectable(true);
    let prompt = |q: String| col().w_full().radius(12.0).fill(l.accent.alpha(0.09)).px(16.0).py(13.0).gap(5.0).child(label("You")).child(message(q));
    let mut body = col().key(format!("chat-scroll-{}",fid.0)).grow(1.0).min_h(0.0).w_full().scroll(ScrollSpec::stick_bottom()).gap(14.0);
    for (q,a) in &c.turns {
        body = body.child(prompt(q.clone())).child(label(NAME)).child(message(a.clone()));
    }
    body = body.child(prompt(task.words.clone()));
    // The pinned status already quotes the agent's newest update.
    let duplicate = run.as_ref().is_some_and(|r| r.said && r.question.is_none())
        && c.steps.last().is_some_and(|line| line.starts_with("Claude Code · "));
    let recent = &c.steps[..c.steps.len() - usize::from(duplicate)];
    if !recent.is_empty() {
        let mut steps = col().w_full().gap(6.0).px(12.0).border_sides([0.0,0.0,0.0,2.0], l.accent.alpha(0.45));
        for line in recent.iter().rev().take(4).rev() {
            steps = steps.child(text(line.clone()).font(l.font(13.0,460.0)).color(l.muted).truncate().w_full());
        }
        body = body.child(steps);
    }
    let mut page = page.child(header);
    if let Some(r) = run.as_ref().filter(|r| r.question.is_none()) {
        let controls = row().w_full().gap(12.0).center_y()
            .child(text(r.line.clone()).key(format!("folder-say-{}",fid.0)).font(l.font(13.0,480.0)).color(l.ink).wrap().wrap_anywhere().grow(1.0).min_w(0.0))
            .child(Button::new(l,"Stop").press(move |s: &mut State,tx| {
                agent_task::stop(s,fid);
                tx.animated();
            }).key(format!("chat-stop-{}",fid.0)));
        page = page.child(body).child(controls);
    } else if run.is_some() {
        if let Some(controls) = crate::view::agent_row::under(s,l,f,run) {
            page = page.child(body).child(controls);
        } else { page = page.child(body); }
    } else {
        if let Some(outcome) = task.outcome {
            body = body.child(message(outcome.line(NAME).to_string()));
            if let Some(detail) = &task.detail { body = body.child(message(detail.clone())); }
            for act in agent_rows::actions(s,f).into_iter().filter(|a| !matches!(a,agent_rows::Act::Read | agent_rows::Act::Copy)) {
                body = body.child(Button::new(l,act.words()).press(move |s: &mut State, tx| agent_rows::press(s,fid,act,tx)));
            }
        }
        if task.sentence.is_some() {
            body = body.child(label(NAME)).child(message(agent_task::answer_text(task)).key(format!("chat-answer-{}",fid.0)))
                .child(row().child(Button::new(l,"Copy answer").quiet().press(move |s: &mut State,tx| s.copy_answer(fid,tx)).key(format!("answer-copy-{}",fid.0))));
        }
        let field = Field::new(l,format!("follow-{}",fid.0),"Follow-up",&c.draft).placeholder("Ask a follow-up…")
            .on_enter(move |s: &mut State, tx| agent_task::follow(s,fid,tx))
            .edit(move |s: &mut State| &mut s.tasks.chats.get_mut(&fid).unwrap().draft).grow(1.0).min_w(0.0);
        page = page.child(body).child(row().w_full().center_y().gap(8.0).child(field)
            .child(Button::new(l,"Send").primary().disabled(c.draft.text.trim().is_empty()).press(move |s: &mut State,tx| agent_task::follow(s,fid,tx)).key(format!("send-{}",fid.0))));
    }
    page
}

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
    let close = Button::new(&l, "Close").press(|s: &mut State, tx: &mut Tx| {
        s.cancel_confirm(tx);
    }).key("confirm-cancel").tab_always(true);
    let copy = Button::new(&l, "Copy answer").primary().press(move |s: &mut State, tx: &mut Tx| s.copy_answer(fid, tx)).key("answer-copy").tab_always(true);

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
