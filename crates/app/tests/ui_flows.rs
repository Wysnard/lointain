//! The headless UI flows in one binary: each module is one flow file (`ui_flows/*.rs`), and
//! `common` holds the harness helpers they shared as copies.

mod common;

#[path = "ui_flows/archived_spaces.rs"]
mod archived_spaces;
#[path = "ui_flows/audio_tabs.rs"]
mod audio_tabs;
#[path = "ui_flows/battle_test.rs"]
mod battle_test;
#[path = "ui_flows/bookmark_import.rs"]
mod bookmark_import;
#[path = "ui_flows/break_scenarios.rs"]
mod break_scenarios;
#[path = "ui_flows/close_and_undo.rs"]
mod close_and_undo;
#[path = "ui_flows/copy_hint.rs"]
mod copy_hint;
#[path = "ui_flows/design_audit_fixes.rs"]
mod design_audit_fixes;
#[path = "ui_flows/downloads_drawer.rs"]
mod downloads_drawer;
#[path = "ui_flows/duplicate_tabs.rs"]
mod duplicate_tabs;
#[path = "ui_flows/empty_states.rs"]
mod empty_states;
#[path = "ui_flows/extensions_manager.rs"]
mod extensions_manager;
#[path = "ui_flows/folders.rs"]
mod folders;
#[path = "ui_flows/history.rs"]
mod history;
#[path = "ui_flows/hover_preview.rs"]
mod hover_preview;
#[path = "ui_flows/link_preview.rs"]
mod link_preview;
#[path = "ui_flows/link_status.rs"]
mod link_status;
#[path = "ui_flows/markers.rs"]
mod markers;
#[path = "ui_flows/nav_history.rs"]
mod nav_history;
#[path = "ui_flows/page_menu.rs"]
mod page_menu;
#[path = "ui_flows/recovery.rs"]
mod recovery;
#[path = "ui_flows/selection_drag.rs"]
mod selection_drag;
#[path = "ui_flows/sidebar_peek.rs"]
mod sidebar_peek;
#[path = "ui_flows/sidebar_scroll.rs"]
mod sidebar_scroll;
#[path = "ui_flows/site_info.rs"]
mod site_info;
#[path = "ui_flows/sleeping_tabs.rs"]
mod sleeping_tabs;
#[path = "ui_flows/space_context_menu.rs"]
mod space_context_menu;
#[path = "ui_flows/space_create.rs"]
mod space_create;
#[path = "ui_flows/space_rename.rs"]
mod space_rename;
#[path = "ui_flows/space_swipe.rs"]
mod space_swipe;
#[path = "ui_flows/spaces_bar.rs"]
mod spaces_bar;
#[path = "ui_flows/spaces_footer.rs"]
mod spaces_footer;
#[path = "ui_flows/split_toolbar.rs"]
mod split_toolbar;
#[path = "ui_flows/switcher.rs"]
mod switcher;
#[path = "ui_flows/tab_events.rs"]
mod tab_events;
#[path = "ui_flows/tab_search.rs"]
mod tab_search;
#[path = "ui_flows/tab_selection.rs"]
mod tab_selection;
#[path = "ui_flows/visual_audit_fixes.rs"]
mod visual_audit_fixes;
#[path = "ui_flows/zoom.rs"]
mod zoom;
