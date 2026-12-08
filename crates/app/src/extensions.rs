//! Extensions in the command bar: "Open Bitwarden" opens an extension's popup (or its options
//! page) as a tab, so one that needs its popup, like a password manager to unlock, is usable
//! without a toolbar.
//!
//! Cut: delete this file and its `mod extensions;` line in lib.rs; in state.rs drop the
//! `extensions::commands` line in `results` and the `extensions::run` call in `choose`, and the
//! `extensions` field. Content scripts and background pages keep working; popups are then
//! unreachable again.

use std::path::Path;

use lointain_core::commands::ModCommand;
use sha2::{Digest, Sha256};

use crate::state::State;

const PREFIX: &str = "ext:";

#[derive(Clone, Debug, PartialEq)]
pub struct Extension {
    pub id: String,
    pub name: String,
    /// The page to open, relative to the extension: its popup, else its options page.
    pub page: Option<String>,
}

/// Chromium's id for an unpacked extension: SHA-256 of its absolute path, the first 32 hex
/// digits written with the letters a to p.
pub fn unpacked_id(path: &Path) -> String {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let hash = Sha256::digest(path.to_string_lossy().as_bytes());
    hash.iter().take(16).flat_map(|b| [b >> 4, b & 15]).map(|n| (b'a' + n) as char).collect()
}

/// Reads each folder's manifest.json. Folders without one are skipped (main reports them).
pub fn read(paths: &[std::path::PathBuf]) -> Vec<Extension> {
    paths
        .iter()
        .filter_map(|p| {
            let m: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(p.join("manifest.json")).ok()?).ok()?;
            let s = |v: &serde_json::Value| v.as_str().map(str::to_string);
            let name = s(&m["name"]).filter(|n| !n.starts_with("__MSG_")).unwrap_or_else(|| p.file_name().unwrap_or_default().to_string_lossy().into_owned());
            let page = s(&m["action"]["default_popup"])
                .or_else(|| s(&m["browser_action"]["default_popup"]))
                .or_else(|| s(&m["options_ui"]["page"]))
                .or_else(|| s(&m["options_page"]));
            Some(Extension { id: unpacked_id(p), name, page })
        })
        .collect()
}

pub fn commands(s: &State) -> Vec<ModCommand> {
    s.extensions
        .iter()
        .filter_map(|e| {
            let page = e.page.as_ref()?;
            Some(ModCommand {
                id: format!("{PREFIX}chrome-extension://{}/{}", e.id, page.trim_start_matches('/')),
                title: format!("Open {}", e.name),
                keywords: "extension addon plugin popup unlock".into(),
            })
        })
        .collect()
}

/// Runs `id` when it is an extension command. False for anything else.
pub fn run(s: &mut State, id: &str) -> bool {
    let Some(url) = id.strip_prefix(PREFIX) else { return false };
    s.open_tab(url);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_follows_chromiums_rule_for_unpacked_extensions() {
        // An id Chromium gave a real run for this path (review round 3, chrome-extension://…/popup.html).
        let p = Path::new("/Users/vincentlay/.t3/worktrees/lointain/t3-af5763e4-c017546fd7f1d8d3/target/judge3-home/extensions/lointain-hello");
        assert_eq!(unpacked_id(p), "dikfogncgjnkabgecclhdnlicgdmakig");
    }

    #[test]
    fn the_popup_is_the_page_to_open() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../defaults/extensions/lointain-hello");
        let e = read(&[here]);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].name, "Lointain Hello");
        assert_eq!(e[0].page.as_deref(), Some("popup.html"));
    }
}
