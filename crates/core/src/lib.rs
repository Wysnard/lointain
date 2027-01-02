//! Lointain's browser model: spaces, tabs, the command bar's ranking, theme and config.
//! Nothing here draws or talks to Chromium, so all of it is tested on its own.

pub mod agent_egress;
pub mod agent_pill;
pub mod agent_place;
pub mod agent_policy;
pub mod agent_program;
pub mod agent_risk;
pub mod agent_row;
pub mod agent_run;
pub mod agent_task;
pub mod bookmark_import;
pub mod agent_setup;
pub mod chatgpt;
pub mod claude_code;
pub mod codex;
pub mod cli;
pub mod commands;
pub mod config;
pub mod config_edit;
pub mod derive;
pub mod duplicate;
pub mod ext_manage;
pub mod ext_mirror;
pub mod history;
pub mod history_sweep;
pub mod import;
pub mod import_sources;
pub mod keys;
pub mod link_preview;
pub mod link_status;
pub mod mcp;
pub mod model;
pub mod page_op;
pub mod page_sanitize;
pub mod picks;
pub mod report;
pub mod scope;
pub mod session;
pub mod shelf;
pub mod settings;
pub mod settings_events;
pub mod suggest;
pub mod theme;
pub mod toast;
pub mod url;
pub mod window;

pub use model::{
    ArchiveId, ArchivedFolder, ArchivedFolderEntry, ArchivedSpace, ArchivedSplit, ArchivedTab, Axis, Browser, CloseOutcome, Folder, FolderId,
    FolderOwner, HeldPage, JarId, JarMap, JarPlan, Placement, Refused, Section, Side, Space, SpaceColor, SpaceId, Split, Tab, TabId, TabKind,
};
