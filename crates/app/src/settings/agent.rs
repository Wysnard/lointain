//! Settings → Agent: which agent it is, Claude Code or Codex, whether it is here and signed in, the
//! switch, the keys that hand a task over, and what it may do. The look at the agent, its words and its one button are
//! the welcome's (`welcome`, `lointain_core::agent_setup`). Lointain has no login of its own.

use lointain_core::agent_setup::Found;
use lointain_ui::bar::key_cap;
use lointain_ui::button::Button;
use lointain_ui::card::{self, Card, ControlRow};
use lointain_core::agent_row::Provider;
use lointain_ui::inputs::{Segmented, Switch, muted_fg};

use super::view::finds;
use super::*;
use crate::welcome;

const WORDS: &str = "ask your agent claude code codex openai chatgpt anthropic which command bar option return task installed signed in sign in login set up terminal keys allowed may do permissions ai assistant";

/// Whether the agent's card is on screen, by its page or by a search.
pub(crate) fn shown(s: &State) -> bool {
    if !s.settings_active() {
        return false;
    }
    let query = s.settings.search.text.trim();
    if query.is_empty() {
        return s.settings.section == Section::Agent;
    }
    finds(Some(&Section::Agent.query_within(&query.to_ascii_lowercase())), &["agents.ask", "agents.program"], WORDS)
}

/// How long a search shows the agent's card before the agent is asked: a letter on its way to
/// "downloads" finds it too.
const SETTLED: f64 = 0.6;

/// Looks at the agent each time its card comes on screen, and stops waiting for it when it goes.
pub(crate) fn poll(s: &mut State, clock: f64, tx: &mut Tx) {
    if !shown(s) {
        if s.settings.agent_shown.take().is_some() && !s.welcome.open {
            s.welcome.agent.leave();
            s.welcome.agent_trouble = None;
        }
        return;
    }
    let (since, looked) = *s.settings.agent_shown.get_or_insert((clock, false));
    if looked {
        return;
    }
    let left = if s.settings.search.text.trim().is_empty() { 0.0 } else { since + SETTLED - clock };
    if left > 0.0 {
        tx.wake_after(std::time::Duration::from_secs_f64(left));
        return;
    }
    s.settings.agent_shown = Some((since, true));
    welcome::look_at_agent(s);
}

const MAY: &str = "Read and act on pages in the Space you ask from, with the accounts you are signed in to there, and send what it reads to other sites.";
const ASKS: &str = "Before it pays, books, sends, posts or deletes. Lointain also holds its click on a button named for one of these until you say yes. That is a safety net, not a guarantee.";
const NEVER: &str = "Your other Spaces, private browsing, your files, or a shell on your Mac.";

pub(super) fn cards(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if !finds(query, &["agents.ask", "agents.program"], WORDS) {
        return;
    }
    let pad = if compact { 14.0 } else { 20.0 };
    let mut rows = vec![ControlRow::new(l, "Your agent").note("Tasks go to this one. It is the program on your Mac, signed in as you signed it in.").stacked(compact || narrow).control(which(s, l, compact || narrow)), status(s, l, narrow), ControlRow::new(l, "Ask your agent from the command bar").control(switch(s, l))];
    // Off, with no agent to hand it to, or in private browsing, the keys do nothing.
    if crate::agent_task::offered(s) && matches!(s.welcome.agent.found(), Some(Found::Ready | Found::Unsure)) {
        rows.push(ControlRow::new(l, "Give it a task").note("Open the bar, type it, then hand it over.").control(keys(s, l)).key("settings-agent-keys"));
    } else if s.config.agents.ask && s.b.in_private() {
        rows.push(text("Your agent does not work in private browsing. Switch to another Space to give it a task.").key("settings-agent-private").font(l.small()).color(muted_fg(l)).wrap());
    }
    out.push(Card::new(l).padding(pad).children(card::divided(l, rows)).view().key("settings-card-agent"));
    let may = [(&icons::CHECK, "It may", MAY), (&icons::BELL, "It is told to ask first", ASKS), (&icons::LOCK, "It cannot reach", NEVER)].map(|(ic, title, words)| {
        row().w_full().min_w(0.0).gap(12.0).items_start()
            .child(el().pt(1.0).child(icon(ic, 15.0).color(muted_fg(l))))
            .child(col().grow(1.0).min_w(0.0).gap(2.0)
                .child(text(title).font(l.font(13.0, 550.0)).color(l.ink))
                .child(text(words).font(l.small()).color(muted_fg(l)).wrap()))
    });
    out.push(Card::new(l).title(if s.config.agents.ask { "What it may do" } else { "What it may do once it is on" }).padding(pad).children(card::divided(l, may)).view().key("settings-card-agent-may"));
}

/// The agent, what a look found, and the one button while something is missing.
fn status(s: &State, l: &Look, stack: bool) -> El {
    let setup = &s.welcome.agent;
    let ready = setup.ready();
    let end = setup.need().map(|_| {
        Button::new(l, welcome::agent_button(setup))
            .primary_if(!setup.waiting())
            .press(|s: &mut State, tx: &mut Tx| {
                welcome::set_up_agent(s, tx.clock());
                tx.animated();
            })
            .key("settings-agent-setup")
    });
    // Its mark stands by the words it belongs to.
    let note = row()
        .w_full()
        .min_w(0.0)
        .gap(5.0)
        .center_y()
        .children(ready.then(|| icon(&icons::CHECK, 13.0).color(l.good_ink).shrink_by(0.0)))
        .child(text(welcome::agent_note(setup)).key("settings-agent-note").role("status").font(l.small()).color(if ready { l.good_ink } else { muted_fg(l) }).wrap().grow(1.0).w(0.0).min_w(0.0));
    let words = col().grow(1.0).min_w(0.0).gap(2.0).child(text(s.welcome.agent_is.name()).font(l.font(13.0, 550.0)).color(l.ink)).child(note);
    let who = row().grow(1.0).min_w(0.0).gap(12.0).center_y().child(icons::agent_el(l, s.welcome.agent_is.name(), 28.0)).child(words);
    let line = if stack && setup.need().is_some() {
        col().w_full().min_w(0.0).gap(10.0).child(who.grow(0.0).w_full()).children(end)
    } else {
        row().w_full().min_w(0.0).gap(16.0).center_y().child(who).children(end)
    };
    let say = welcome::agent_say(s);
    let mut block = col().key("settings-agent-status").w_full().min_w(0.0).gap(10.0).child(line);
    if matches!(setup.found(), Some(Found::NotInstalled | Found::SignedOut | Found::Unsure)) {
        block = block.child(text(welcome::agent_needs(s.welcome.agent_is)).key("settings-agent-needs").font(l.small()).color(muted_fg(l)).wrap());
    }
    if !say.is_empty() {
        let trouble = s.welcome.agent_trouble.is_some();
        block = block.child(text(say).key("settings-agent-say").role("status").font(l.small()).color(if trouble { l.danger_tone().ink } else { muted_fg(l) }).wrap());
    }
    if s.welcome.agent_trouble.is_some() && setup.found() == Some(Found::NotInstalled) {
        block = block.child(row().child(Button::new(l, "Read how").small().press(|s: &mut State, tx: &mut Tx| {
            crate::agent_task::read_how(s, s.welcome.agent_is);
            tx.animated();
        }).key("settings-agent-read")));
    }
    block
}

/// Claude Code or Codex. With none chosen, the one on this Mac is lit.
fn which(s: &State, l: &Look, stretch: bool) -> El {
    Segmented::new(l, "settings-agent-program").options(Provider::ALL.map(|p| (p.key(), p.name()))).current(s.welcome.agent_is.key()).stretch(stretch).pick(|s: &mut State, program, tx| {
        welcome::choose_agent(s, program);
        tx.animated();
    })
}

fn switch(s: &State, l: &Look) -> El {
    Switch::new(l, "Ask your agent from the command bar").on(s.config.agents.ask).press(|s: &mut State, tx| {
        toggle_ask_agent(s);
        tx.animated();
    }).key("settings-toggle-ask-agent")
}

fn keys(s: &State, l: &Look) -> El {
    let bar = s.keymap.hint("bar.open");
    row().gap(6.0).center_y().shrink_by(0.0).children((!bar.is_empty()).then(|| key_cap(l, &bar))).child(key_cap(l, "⌥↵"))
}
