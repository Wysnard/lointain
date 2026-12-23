//! A trial, not a feature: hand one browsing task to the person's own Claude Code, Codex or
//! OpenCode, locked so that only `lointain mcp` works, and attack it. The findings are in
//! `docs/reports/agent-trial-2026-12-23.md`; `scripts/agent-trial.sh` runs the real agents.

pub mod acp;
pub mod agents;
pub mod claude;
pub mod codex;
pub mod drive;
pub mod fixtures;
pub mod lointain;
pub mod probe;
pub mod procs;
pub mod record;
pub mod show;

/// 16 random bytes from the system, as hex: names for one run's folders and canaries.
pub fn random_hex() -> String {
    let mut bytes = [0u8; 16];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom").expect("/dev/urandom"), &mut bytes).expect("random bytes");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
