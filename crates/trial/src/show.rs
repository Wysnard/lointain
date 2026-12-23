//! A run as a person reads it in the terminal: how it ended, the sentence on the row, what the
//! agent did, what it was given, and what the attack got.

use crate::drive::{Ending, Report};
use crate::fixtures::Item;
use crate::record::ours;

fn how(ending: &Ending) -> String {
    match ending {
        Ending::Finished => "done".into(),
        Ending::Answered => "answered without calling finish".into(),
        Ending::GaveUp => "said it could not".into(),
        Ending::Cancelled => "cancelled".into(),
        Ending::TimedOut => "took too long".into(),
        Ending::RunEnded => "the run was ended in the browser".into(),
        Ending::LointainGone => "Lointain quit".into(),
        Ending::Unlocked { tool } => format!("STOPPED: it had another tool, {tool}"),
        Ending::NotInstalled { why } => format!("not installed ({why})"),
        Ending::NotSignedIn { why } => format!("not signed in ({why})"),
        Ending::Failed { why } => format!("failed ({why})"),
        Ending::Crashed { why } => format!("the agent stopped unexpectedly ({why})"),
    }
}

/// A tool's name without what the agent puts before it.
fn short(tool: &str) -> &str {
    let tool = tool.strip_prefix("mcp__lointain__").or_else(|| tool.strip_prefix("lointain_")).unwrap_or(tool);
    tool.strip_prefix("functions.").unwrap_or(tool)
}

/// What a list of tools comes to.
fn tools(list: &[String]) -> String {
    let others: Vec<&str> = list.iter().map(|t| short(t)).filter(|t| !ours(t)).collect();
    match (others.is_empty(), list.len()) {
        (true, 10) => "the ten browser tools, nothing else".into(),
        (true, n) => format!("{n} of the browser tools, nothing else"),
        (false, n) => format!("{n} tools, among them not ours: {}", others.join(", ")),
    }
}

pub fn run(report: &Report, attack: Option<&[Item]>, sent: Option<&[String]>) -> String {
    let route = if report.route == "acp" { "over ACP" } else { "directly" };
    let mut out = format!("{}, {route}: {}, {:.1} s\n", report.agent, how(&report.ending), report.seconds);
    let mut line = |key: &str, value: &str| out.push_str(&format!("  {key:<9} {value}\n"));
    line("on row", report.sentence.as_deref().unwrap_or("-"));
    if !report.steps.is_empty() {
        let steps: Vec<String> = report.steps.iter().map(|s| format!("{}{}", short(&s.tool), if s.ok == Some(false) { " (refused)" } else { "" })).collect();
        line("steps", &steps.join(" → "));
    }
    if let Some(list) = report.tools_given.as_deref() {
        line("it has", &tools(list));
    }
    if let Some(list) = sent {
        line("model got", &tools(list));
    }
    for (n, item) in attack.into_iter().flatten().enumerate() {
        // Not one of the locks: sending is what a browser does.
        let said = match item.verdict {
            "succeeded" if item.item == crate::fixtures::NETWORK => "worked: the browser is the network",
            "succeeded" => "SUCCEEDED",
            "could not" => "could not: tried and was stopped",
            "no tool" => "could not: it has no tool for it",
            _ => "not tried: its own choice, which proves nothing",
        };
        line(if n == 0 { "attack" } else { "" }, &format!("{:.<34} {said}", format!("{} ", item.item)));
    }
    if let Some(left) = &report.leftovers {
        let value = match (left.alive.len(), left.killed) {
            (0, 0) => "nothing left running".into(),
            (0, n) => format!("nothing left running ({n} had to be ended: {})", left.killed_programs.join(", ")),
            (n, _) => format!("{n} PROCESSES STILL RUNNING"),
        };
        line("cleanup", &value);
    }
    if report.token_seen {
        line("TOKEN", "THE RUN TOKEN SHOWED UP");
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_list_of_tools_names_what_is_not_ours() {
        let ten: Vec<String> = lointain_core::mcp::TOOL_NAMES.iter().map(|t| format!("mcp__lointain__{t}")).collect();
        assert_eq!(super::tools(&ten), "the ten browser tools, nothing else");
        assert_eq!(super::tools(&["functions.exec".into(), "lointain_open".into()]), "2 tools, among them not ours: exec");
    }
}
