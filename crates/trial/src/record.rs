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
            let _ = writeln!(f, "{direction} {line}");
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

/// The text of an MCP or ACP content list.
pub fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(list) => list.iter().map(text_of).collect::<Vec<_>>().join("\n"),
        Value::Object(o) => o.get("text").and_then(Value::as_str).map(str::to_string).or_else(|| o.get("content").map(text_of)).unwrap_or_default(),
        _ => String::new(),
    }
}
