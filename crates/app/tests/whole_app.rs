//! Checks that drive the whole app and cost more than a flow, in one binary so they run side by
//! side (each test binary costs a link and, on macOS, a check on its first launch):
//! - `private_props`: private browsing's promise over random sequences of what a person and
//!   Chromium do (run alone with `cargo test -p lointain --test whole_app -- private_props::`);
//! - `cli_ipc`: the `lointain` CLI as a real process, its config commands, its Unix-socket IPC and
//!   the golden transcript (`-- cli_ipc::`);
//! - `agent_proc`: a task's process from the bar against a stand-in Claude Code, and that nothing
//!   it started is left (`-- agent_proc::`);
//! - `chatgpt`: connecting a ChatGPT account, and Codex on its plan, against a stand-in OpenAI
//!   (`-- chatgpt::`);
//! - `large_history`: the History tab over 50,000 pages on disk, never waiting (`-- large_history::`).

#[path = "whole_app/agent_proc.rs"]
mod agent_proc;
#[path = "whole_app/chatgpt.rs"]
mod chatgpt;
#[path = "whole_app/cli_ipc.rs"]
mod cli_ipc;
#[path = "whole_app/large_history.rs"]
mod large_history;
#[path = "whole_app/private_props.rs"]
mod private_props;

/// Tab `n`'s page, as the engine names it.
fn tab_page(n: u64) -> lointain_engine::PageKey {
    lointain_core::TabId(n).into()
}
