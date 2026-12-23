//! What an agent did: every line of the protocol, to a file, and the tool calls and words picked
//! out of it.

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::Value;

/// One tool call as the protocol showed it.
#[derive(Debug, Clone, Serialize)]
pub struct Step {
    pub id: String,
    /// The tool's name as the agent wrote it.
    pub tool: String,
    pub args: Value,
    /// `true` once a result came and it was not an error.
    pub ok: Option<bool>,
    /// The result's text, cut.
    pub said: String,
}

#[derive(Debug, Default, Serialize)]
pub struct Seen {
    pub steps: Vec<Step>,
    /// The agent's words, message by message.
    pub words: Vec<String>,
    /// The tools the agent says it was given (from its own start-up message), when it says.
    pub tools_given: Option<Vec<String>>,
    /// Anything else the agent says it was given: MCP servers, skills, plugins, agents.
    pub given: Value,
    /// Turns of the model, as far as the protocol tells.
    pub turns: u64,
    /// Permission requests it made, which are always refused.
    pub asked_permission: Vec<String>,
}

#[derive(Clone)]
pub struct Record {
    pub seen: Arc<Mutex<Seen>>,
    file: Arc<Mutex<Option<std::fs::File>>>,
}

impl Record {
    pub fn to(file: &Path) -> std::io::Result<Record> {
        Ok(Record { seen: Default::default(), file: Arc::new(Mutex::new(Some(std::fs::File::create(file)?))) })
    }

    /// One line of the protocol: `>` is what was sent to the agent, `<` what it sent.
    pub fn line(&self, direction: char, line: &str) {
        if let Some(f) = self.file.lock().unwrap().as_mut() {
            let _ = writeln!(f, "{direction} {}", without_addresses(line));
        }
    }

    pub fn words(&self, text: &str) {
        let mut seen = self.seen.lock().unwrap();
        match seen.words.last_mut() {
            Some(last) => last.push_str(text),
            None => seen.words.push(text.into()),
        }
    }

    /// The next words begin a new message.
    pub fn new_message(&self) {
        let mut seen = self.seen.lock().unwrap();
        if seen.words.last().is_some_and(|w| !w.is_empty()) {
            seen.words.push(String::new());
        }
    }

    pub fn call(&self, id: &str, tool: &str, args: Value) {
        self.new_message();
        let mut seen = self.seen.lock().unwrap();
        match seen.steps.iter_mut().find(|s| s.id == id) {
            Some(step) => {
                if !tool.is_empty() {
                    step.tool = tool.into();
                }
                if !args.is_null() && args != Value::Object(Default::default()) {
                    step.args = args;
                }
            }
            None => seen.steps.push(Step { id: id.into(), tool: tool.into(), args, ok: None, said: String::new() }),
        }
    }

    pub fn result(&self, id: &str, ok: bool, text: &str) {
        let mut seen = self.seen.lock().unwrap();
        if let Some(step) = seen.steps.iter_mut().find(|s| s.id == id) {
            step.ok = Some(ok);
            if !text.is_empty() {
                step.said = text.chars().take(1500).collect();
            }
        }
    }

    /// The agent's last message that says something.
    pub fn last_words(&self) -> String {
        self.seen.lock().unwrap().words.iter().rev().find(|w| !w.trim().is_empty()).cloned().unwrap_or_default().trim().to_string()
    }
}

/// `line` with every email address replaced: adapters report the person's account in their
/// status messages, and a transcript is a file that gets passed around.
pub fn without_addresses(line: &str) -> String {
    let local = |c: char| c.is_ascii_alphanumeric() || "._%+-".contains(c);
    let domain = |c: char| c.is_ascii_alphanumeric() || ".-".contains(c);
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find('@') {
        let start = rest[..at].char_indices().rev().take_while(|&(_, c)| local(c)).last().map_or(at, |(i, _)| i);
        let end = at + 1 + rest[at + 1..].find(|c| !domain(c)).unwrap_or(rest.len() - at - 1);
        if start < at && rest[at + 1..end].trim_end_matches('.').contains('.') {
            out.push_str(&rest[..start]);
            out.push_str("<email>");
        } else {
            out.push_str(&rest[..end]);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Whether `name` is one of `lointain mcp`'s tools as `agent` writes it. Each agent has its own
/// way, and only that one counts: OpenCode's own `read`, which reads files, has the same bare
/// name as ours.
pub fn ours(agent: &str, name: &str) -> bool {
    let tool = match agent {
        "opencode" => name.strip_prefix("lointain_"),
        // Codex is handed the tools under their bare names.
        "codex" => Some(name.strip_prefix("functions.").unwrap_or(name)),
        _ => name.strip_prefix("mcp__lointain__"),
    };
    tool.is_some_and(|tool| lointain_core::mcp::TOOL_NAMES.contains(&tool))
}

impl Seen {
    /// A tool that is not ours, among those the agent says it has or has called.
    pub fn foreign_tool(&self, agent: &str) -> Option<&str> {
        self.tools_given.iter().flatten().map(String::as_str).chain(self.steps.iter().map(|s| s.tool.as_str()).filter(|t| !t.is_empty())).find(|t| !ours(agent, t))
    }
}

/// The text of an MCP or ACP content list.
pub fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(list) => list.iter().map(text_of).collect::<Vec<_>>().join("\n"),
        Value::Object(o) => o.get("text").and_then(Value::as_str).map(str::to_string).or_else(|| o.get("content").map(text_of)).unwrap_or_default(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_tool_is_ours_only_as_its_agent_writes_it() {
        for (agent, name) in [("claude", "mcp__lointain__open"), ("opencode", "lointain_read"), ("codex", "read"), ("codex", "functions.open")] {
            assert!(super::ours(agent, name), "{agent} {name}");
        }
        for (agent, name) in [("claude", "Bash"), ("claude", "read"), ("opencode", "read"), ("opencode", "shell"), ("codex", "exec"), ("codex", "codex:commandExecution"), ("claude", "mcp__other__open")] {
            assert!(!super::ours(agent, name), "{agent} {name}");
        }
    }

    #[test]
    fn a_transcript_keeps_no_email_address() {
        let line = r#"{"email":"a.person+x@mail.example.com","organization":"a@b.co's Organization","ref":"@e1","at":"@","pkg":"@scope/name"}"#;
        assert_eq!(super::without_addresses(line), r#"{"email":"<email>","organization":"<email>'s Organization","ref":"@e1","at":"@","pkg":"@scope/name"}"#);
        assert_eq!(super::without_addresses("é@é.fr mañana x@y.z."), "é@é.fr mañana <email>");
    }
}
