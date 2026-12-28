//! Settings → Agent: whether Claude Code is here and signed in, the switch, the keys that hand a
//! task over, and what the agent may do. The look at Claude Code, its words and its one button are
//! the welcome's (`welcome`, `lointain_core::agent_setup`). Lointain has no login of its own.

use lointain_core::agent_setup::Found;
use lointain_ui::bar::key_cap;
use lointain_ui::button::Button;
use lointain_ui::card::{self, Card, ControlRow};
use lointain_ui::inputs::{Switch, muted_fg};

use super::view::finds;
use super::*;
use crate::welcome;

const WORDS: &str = "ask your agent claude code command bar option return task installed signed in sign in login set up terminal keys allowed may do permissions ai assistant";

/// Whether the agent's card is on screen, by its page or by a search.
pub(crate) fn shown(s: &State) -> bool {
    if !s.settings_active() {
        return false;
    }
    let query = s.settings.search.text.trim();
    if query.is_empty() {
        return s.settings.section == Section::Agent;
    }
    finds(Some(&Section::Agent.query_within(&query.to_ascii_lowercase())), &["agents.ask"], WORDS)
}

/// Looks at the agent each time its card comes on screen, and stops waiting for it when it goes.
pub(crate) fn poll(s: &mut State) {
    let now = shown(s);
    if std::mem::replace(&mut s.settings.agent_shown, now) != now {
        if now {
            welcome::look_at_agent(s);
        } else if !s.welcome.open {
            s.welcome.agent.leave();
            s.welcome.agent_trouble = None;
        }
    }
}

const MAY: &str = "Read and act on pages in your Space, with the accounts you are signed in to there, and send what it reads to other sites.";
const ASKS: &str = "It is told to ask before it pays, books, sends, posts or deletes. Lointain also holds a click on a button that says so until you say yes. That is a safety net, not a guarantee.";
const NEVER: &str = "Private browsing, your files, or a shell on your Mac.";

pub(super) fn cards(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if !finds(query, &["agents.ask"], WORDS) {
        return;
    }
    let pad = if compact { 14.0 } else { 20.0 };
    let mut rows = vec![status(s, l, narrow), ControlRow::new(l, "Ask your agent from the command bar").control(switch(s, l))];
    // Off, the keys do nothing.
    if s.config.agents.ask {
        rows.push(ControlRow::new(l, "Give it a task").note("Open the bar, type it, then hand it over.").control(keys(s, l)).key("settings-agent-keys"));
    }
    out.push(Card::new(l).padding(pad).children(card::divided(l, rows)).view().key("settings-card-agent"));
    let may = [(&icons::CHECK, "It may", MAY), (&icons::BELL, "It asks you first", ASKS), (&icons::LOCK, "It cannot reach", NEVER)].map(|(ic, title, words)| {
        row().w_full().min_w(0.0).gap(12.0).items_start()
            .child(el().pt(1.0).child(icon(ic, 15.0).color(muted_fg(l))))
            .child(col().grow(1.0).min_w(0.0).gap(2.0)
                .child(text(title).font(l.font(13.0, 550.0)).color(l.ink))
                .child(text(words).font(l.small()).color(muted_fg(l)).wrap()))
    });
    out.push(Card::new(l).title("What it may do").padding(pad).children(card::divided(l, may)).view().key("settings-card-agent-may"));
}

/// Claude Code, what a look found, and the one button while something is missing.
fn status(s: &State, l: &Look, stack: bool) -> El {
    let setup = &s.welcome.agent;
    let end = match setup.found() {
        None => None,
        Some(Found::Ready) => Some(icon(&icons::CHECK, 16.0).color(color("#1F6E43")).label("Ready")),
        Some(_) => Some(
            Button::new(l, welcome::agent_button(setup))
                .primary_if(!setup.waiting())
                .press(|s: &mut State, tx: &mut Tx| {
                    welcome::set_up_agent(s, tx.clock());
                    tx.animated();
                })
                .key("settings-agent-setup"),
        ),
    };
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text("Claude Code").font(l.font(13.0, 550.0)).color(l.ink))
        .child(text(welcome::agent_note(setup)).key("settings-agent-note").role("status").font(l.small()).color(muted_fg(l)).wrap());
    let who = row().grow(1.0).min_w(0.0).gap(12.0).center_y().child(icons::agent_el(l, lointain_core::claude_code::NAME, 28.0)).child(words);
    let line = if stack && setup.need().is_some() {
        col().w_full().min_w(0.0).gap(10.0).child(who.grow(0.0).w_full()).children(end)
    } else {
        row().w_full().min_w(0.0).gap(16.0).center_y().child(who).children(end)
    };
    let say = welcome::agent_say(s);
    let mut block = col().key("settings-agent-status").w_full().min_w(0.0).gap(10.0).child(line);
    if !say.is_empty() {
        let trouble = s.welcome.agent_trouble.is_some();
        block = block.child(text(say).key("settings-agent-say").role("status").font(l.small()).color(if trouble { l.danger_tone().ink } else { muted_fg(l) }).wrap());
    }
    if s.welcome.agent_trouble.is_some() && setup.found() == Some(Found::NotInstalled) {
        block = block.child(row().child(Button::new(l, "Read how").small().press(|s: &mut State, tx: &mut Tx| {
            crate::agent_task::get_claude(s);
            tx.animated();
        }).key("settings-agent-read")));
    }
    block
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
