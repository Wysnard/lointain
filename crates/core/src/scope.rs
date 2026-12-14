//! Command bar scope chips and Tab follow-ups: pure state machine and follow-up row builders.
//!
//! Two Tab follow-up paths keep the bar calm and predictable:
//! - **Empty bar + Tab** (when the selected row is not a follow-up command): opens a blue Search
//!   target picker (`BarScope::SearchPicker`) to choose an engine, site, split search, or private
//!   search, then transitions to `BarScope::SearchQuery` so you can type your query directly into
//!   that target.
//! - **Selected follow-up Command + Tab** (at any row index, whether typed or arrowed to): locks a
//!   Command chip (`BarScope::Command`) with a tailored follow-up (`New space`, `Colour &
//!   transparency`, `Split with`, `New tab in split`, `Move tab`, `Delete space`, `Zoom`,
//!   `Spaces`, `Extensions`). One-step commands (`Reload`, `Go back`, …) stay plain Enter-to-run
//!   with no redundant Tab step.
//!
//! Typing a plain search query (e.g. `"rust async"`) stays unscoped with no pill clutter and runs
//! on Enter; inline host completion (`"gi"` -> `"github.com"`) keeps `Tab` / `→` to accept.

use crate::commands::{self, Action, Item, Kind, Target};
use crate::config::Config;
use crate::config_edit::{SEARCH_PRESETS, TomlValue};
use crate::keys::{Chord, Keymap};
use crate::model::{ArchiveId, Browser, Section, SpaceId, TabId, TabKind};
use crate::settings::{self, SettingKind};
use crate::url::{self, Typed};

/// Maximum length (in Unicode scalar values) of a space name entered from the bar or inline editor.
pub use crate::model::MAX_SPACE_NAME;

/// A search target chosen from `BarScope::SearchPicker`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchTarget {
    /// Configured default engine, opened beside the active tab in a split.
    Split,
    /// Configured default engine, opened in private browsing.
    Private,
    /// A built-in engine or reference site (`"DuckDuckGo"`, `"Google"`, `"Kagi"`, `"Wikipedia"`, `"GitHub"`).
    Site(&'static str),
}

/// Result of choosing a `PickSearch(target)` row in `BarScope::SearchPicker`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickSearchOutcome {
    /// No carried query yet: lock `BarScope::SearchQuery { target }` so the user types their query.
    EnterQuery(BarScope),
    /// A query was carried back from `SearchQuery` via Esc: run it on `target` right away.
    Execute(FollowupTarget),
}

/// A locked scope chip in the command bar, entered via Tab on an empty bar or a follow-up Command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BarScope {
    /// Empty bar + Tab: pick a search engine, site, split search, or private search.
    SearchPicker,
    /// After picking a target from `SearchPicker`: type the query to search on `target`.
    SearchQuery { target: SearchTarget },
    /// Follow-up Command + Tab: locked to a command-specific follow-up flow.
    Command(CommandScope),
    /// Space row + Tab (or Enter on current Space): scoped actions, open tabs, and kept links.
    Space(SpaceId),
}

/// Which command follow-up flow is active inside `BarScope::Command`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandScope {
    /// Name a new space before creating it.
    NewSpace,
    /// Rename an existing normal space (defaults to active space when `space` is `None`).
    RenameSpace { space: Option<SpaceId>, from_space_scope: bool },
    /// Name a new kept folder before creating it.
    NewKeptFolder,
    /// Name a new regular folder before creating it.
    NewRegularFolder,
    /// Pick a palette colour, custom `#hex`, or transparency level.
    Appearance,
    /// Pick another tab of this space to open beside the active one.
    SplitWith,
    /// Type an address or search to open in a new tab beside this one.
    NewTabInSplit,
    /// Move the active tab to another space, reorder it, or pin/unpin it.
    MoveTab,
    /// Explicit confirmation before deleting the active space / ending private browsing.
    DeleteSpace,
    /// Explicit confirmation before archiving a normal space (warns about unsaved edits).
    ArchiveSpace { space: Option<SpaceId>, from_space_scope: bool },
    /// Searchable picker of archived Spaces (Restore via Enter/click, or direct permanent delete).
    ArchivedSpaces,
    /// Separate danger confirmation before permanently deleting a specific archived Space.
    DeleteArchivedSpace(ArchiveId),
    /// Pick Zoom in, Zoom out, or Actual size (stays open for repeated steps).
    Zoom,
    /// Jump to any normal space.
    Spaces,
    /// Open or manage extensions.
    Extensions,
    /// Browse and toggle/edit every Lointain setting, shortcut, or reset defaults.
    Settings,
    /// Edit a specific `Config` parameter by its canonical dot-key.
    SettingEdit(&'static str),
    /// Browse every bindable keyboard shortcut (`keys.toml`).
    Shortcuts,
    /// Rebind, unbind, or reset a specific keyboard shortcut command id.
    ShortcutEdit(&'static str),
    /// Explicit confirmation before resetting all settings to defaults.
    ResetSettings,
}

/// What picking a follow-up row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FollowupTarget {
    /// Choose a target in `SearchPicker` (enters `SearchQuery`, or searches immediately if a query is carried).
    PickSearch(SearchTarget),
    /// Informational prompt row (e.g. incomplete `#hex`); Enter stays open.
    Prompt,
    /// Open a search URL in a new tab (or current tab in Edit mode).
    Search(String),
    /// Open a URL or search beside the active tab in a split.
    SearchSplit(String),
    /// Open a search URL in private browsing.
    SearchPrivate(String),
    /// Create a new space with the given name and switch to it.
    CreateSpace(String),
    /// Rename an existing normal space in place without changing its identity, order, or tabs.
    RenameSpace { space: SpaceId, name: String },
    /// Create a new single-level folder in the current space with the given name and section.
    CreateFolder { name: String, kept: bool },
    /// Confirmed deletion of the current space.
    ConfirmDeleteSpace,
    /// Confirmed archiving of a specific normal space.
    ConfirmArchiveSpace(SpaceId),
    /// Restore an archived space back to active browsing.
    RestoreArchivedSpace(ArchiveId),
    /// Confirmed permanent deletion of an archived space.
    ConfirmDeleteArchivedSpace(ArchiveId),
    /// Pair the active tab with this tab in a split.
    SplitWithTab(TabId),
    /// Run a built-in action.
    Action(Action),
    /// Run a mod/appearance/move/extension command by id.
    Mod(String),
    /// Switch to a space.
    Space(SpaceId),
    /// Keep the current space's active page as a resting kept link in this space (preserving the
    /// original tab in its space; deduplicating if already kept).
    KeepCurrentInSpace(SpaceId),
    /// Move the current space's active regular tab to this space (preserving Regular tier, with Undo).
    MoveActiveTabToSpace(SpaceId),
    /// Switch to (or reopen if closed kept/pinned) a tab inside a scoped space.
    SelectTab(TabId),
    /// Transition into a nested `CommandScope` without closing the command bar.
    EnterScope(CommandScope),
    /// Apply and persist a single `Config` parameter change.
    SetConfig { key: &'static str, raw: String },
    /// Apply and persist a search engine preset (`search.name` + `search.url`).
    SetSearchPreset { name: &'static str, url: &'static str },
    /// Apply and persist a `keys.toml` shortcut change (`None` = reset to default, `Some([])` = unbind).
    SetShortcut { id: &'static str, chords: Option<Vec<String>>, replace: bool },
    /// Confirmed reset of all settings to defaults (preserving extensions).
    ConfirmResetSettings,
    /// Reset all keyboard shortcuts in `keys.toml` to defaults.
    ResetAllShortcuts,
    /// Pop one scope level back (or restore the prior query) without running anything.
    Cancel,
}

/// One row shown inside a locked `BarScope`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FollowupItem {
    pub kind: Kind,
    pub title: String,
    pub subtitle: String,
    pub action_label: &'static str,
    pub target: FollowupTarget,
    /// Optional quiet tag for distinct per-row info (e.g. `+`, `−`, `100%`, `Protected`).
    pub badge: Option<&'static str>,
    /// Optional section header shown when a new group begins in the unfiltered follow-up list.
    pub group: Option<&'static str>,
    pub danger: bool,
}

/// Which visual mode the command bar is currently expressing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualMode {
    Neutral,
    Query,
    Command,
    Danger,
}

/// The active visual mode for the command bar given an optional locked scope, the currently
/// highlighted row, the typed query, and the highlighted row index.
pub fn visual_mode(scope: Option<&BarScope>, selected: Option<&Item>, query: &str, sel: usize) -> VisualMode {
    if let Some(sc) = scope {
        return match sc {
            BarScope::SearchPicker | BarScope::SearchQuery { .. } => VisualMode::Query,
            BarScope::Command(CommandScope::DeleteSpace | CommandScope::ResetSettings | CommandScope::DeleteArchivedSpace(_)) => VisualMode::Danger,
            BarScope::Command(_) => VisualMode::Command,
            BarScope::Space(_) => VisualMode::Neutral,
        };
    }
    if query.trim().is_empty() && sel == 0 {
        return VisualMode::Neutral;
    }
    match selected.map(|i| (&i.kind, &i.target)) {
        Some((Kind::Search, _)) if !query.trim().is_empty() => VisualMode::Query,
        Some((Kind::Command, Target::Action(Action::DeleteSpace | Action::EndPrivate))) => VisualMode::Danger,
        Some((Kind::Command, _)) => VisualMode::Command,
        _ => VisualMode::Neutral,
    }
}

/// Maps a command row to its tailored `CommandScope`, returning `None` for one-step commands that
/// have nothing extra to configure (so Tab never opens a pointless dead step).
pub fn command_scope_for_item(item: &Item) -> Option<CommandScope> {
    if item.kind != Kind::Command {
        return None;
    }
    match &item.target {
        Target::Action(a) => match a {
            Action::NewSpace => Some(CommandScope::NewSpace),
            Action::RenameSpace => Some(CommandScope::RenameSpace { space: None, from_space_scope: false }),
            Action::NewKeptFolder => Some(CommandScope::NewKeptFolder),
            Action::NewRegularFolder => Some(CommandScope::NewRegularFolder),
            Action::Appearance => Some(CommandScope::Appearance),
            Action::SplitWith => Some(CommandScope::SplitWith),
            Action::NewTabInSplit => Some(CommandScope::NewTabInSplit),
            Action::MoveTabUp | Action::MoveTabDown => Some(CommandScope::MoveTab),
            Action::DeleteSpace | Action::EndPrivate => Some(CommandScope::DeleteSpace),
            Action::ArchiveSpace => Some(CommandScope::ArchiveSpace { space: None, from_space_scope: false }),
            Action::ArchivedSpaces => Some(CommandScope::ArchivedSpaces),
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => Some(CommandScope::Zoom),
            Action::NextSpace | Action::PrevSpace => Some(CommandScope::Spaces),
            Action::Extensions | Action::LoadExtension => Some(CommandScope::Extensions),
            Action::Settings => Some(CommandScope::Settings),
            _ => None,
        },
        Target::Mod(id) => {
            if id.starts_with("look:") {
                Some(CommandScope::Appearance)
            } else if id.starts_with("move-tab:") {
                Some(CommandScope::MoveTab)
            } else if id.starts_with("ext:") {
                Some(CommandScope::Extensions)
            } else if id == "lointain:keys" {
                Some(CommandScope::Shortcuts)
            } else if let Some(key) = id.strip_prefix("setting:open:") {
                settings::find(key).map(|s| CommandScope::SettingEdit(s.key))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Maps a space row to its `SpaceId` when eligible for Space options (never inside private browsing).
pub fn space_scope_for_item(item: &Item, in_private: bool) -> Option<SpaceId> {
    if in_private || item.kind != Kind::Space {
        return None;
    }
    match item.target {
        Target::Space(id) => Some(id),
        _ => None,
    }
}

/// Pure transition: attempts to enter a follow-up scope when the user presses `Tab`.
///
/// Preconditions:
/// - Must not already be in a scope (`current_scope.is_none()`).
/// - Must not have an active inline host completion (`!has_completion`, because `Tab` accepts it).
/// - If the bar is empty AND `sel == 0`: ALWAYS enters `BarScope::SearchPicker` (even in a
///   brand-new space with zero open tabs where row 0 is a suggested command).
/// - Otherwise, if `selected` is a follow-up Command (whether typed or arrowed to at `sel > 0`):
///   enters that command's `BarScope::Command(...)` and saves `query`.
/// - Typing a plain search query (`Kind::Search` with non-empty text) or selecting a one-step
///   command returns `None`.
///
/// Returns `Some((new_scope, saved_query))` on success, `None` when refused.
pub fn enter_scope(
    current_scope: Option<&BarScope>,
    selected: Option<&Item>,
    query: &str,
    sel: usize,
    has_completion: bool,
) -> Option<(BarScope, String)> {
    if current_scope.is_some() || has_completion {
        return None;
    }
    let empty = query.trim().is_empty();
    if empty && sel == 0 {
        return Some((BarScope::SearchPicker, String::new()));
    }
    if let Some(item) = selected
        && let Some(cmd) = command_scope_for_item(item)
    {
        return Some((BarScope::Command(cmd), query.to_string()));
    }
    if let Some(item) = selected
        && let Some(space_id) = space_scope_for_item(item, false)
    {
        return Some((BarScope::Space(space_id), query.to_string()));
    }
    if empty {
        return Some((BarScope::SearchPicker, String::new()));
    }
    None
}

/// Pure transition: pops one scope level on Backspace (when input is empty) or Escape.
///
/// Returns `Some((next_scope, next_input, next_saved_query))`:
/// - `SearchQuery` pops back to `SearchPicker` and preserves any non-empty `active_input` inside
///   `next_saved_query` so changing engines never throws away what the user typed.
/// - `SearchPicker` pops back to unscoped (`None`) and restores `saved_query`, or preserves any
///   non-empty filter text the user typed in the picker so Esc never discards typed words.
/// - `Command(_)` pops back to unscoped (`None`) and restores `saved_query` verbatim.
/// - `None` returns `None` (refused).
pub fn pop_scope(
    current_scope: Option<&BarScope>,
    active_input: &str,
    saved_query: &str,
) -> Option<(Option<BarScope>, String, String)> {
    match current_scope? {
        BarScope::SearchQuery { .. } => {
            let kept = if !active_input.trim().is_empty() {
                active_input.to_string()
            } else {
                saved_query.to_string()
            };
            Some((Some(BarScope::SearchPicker), String::new(), kept))
        }
        BarScope::SearchPicker => {
            let restored = if !saved_query.trim().is_empty() {
                saved_query.to_string()
            } else {
                active_input.to_string()
            };
            Some((None, restored, String::new()))
        }
        BarScope::Command(CommandScope::SettingEdit(_) | CommandScope::ResetSettings) => {
            Some((Some(BarScope::Command(CommandScope::Settings)), String::new(), saved_query.to_string()))
        }
        BarScope::Command(CommandScope::ShortcutEdit(_)) => {
            Some((Some(BarScope::Command(CommandScope::Shortcuts)), String::new(), saved_query.to_string()))
        }
        BarScope::Command(CommandScope::RenameSpace { space: Some(id), from_space_scope: true }) => {
            Some((Some(BarScope::Space(*id)), String::new(), saved_query.to_string()))
        }
        BarScope::Command(CommandScope::ArchiveSpace { space: Some(id), from_space_scope: true }) => {
            Some((Some(BarScope::Space(*id)), String::new(), saved_query.to_string()))
        }
        BarScope::Command(CommandScope::DeleteArchivedSpace(_)) => {
            Some((Some(BarScope::Command(CommandScope::ArchivedSpaces)), String::new(), saved_query.to_string()))
        }
        BarScope::Command(_) | BarScope::Space(_) => Some((None, saved_query.to_string(), String::new())),
    }
}

/// Pure transition: what pressing Enter on a `PickSearch(target)` row in `SearchPicker` does.
/// When a query was carried back from `SearchQuery` via Esc, runs it immediately on `target`
/// (matching the row's `"Search"` / `"Open beside"` / `"Private"` action label); otherwise locks
/// `BarScope::SearchQuery { target }` so the user can type their query.
pub fn pick_search_step(
    target: SearchTarget,
    carried_query: &str,
    default_name: &str,
    default_template: &str,
) -> PickSearchOutcome {
    let q = carried_query.trim();
    if q.is_empty() {
        return PickSearchOutcome::EnterQuery(BarScope::SearchQuery { target });
    }
    let rows = search_query_followups(target, q, default_name, default_template);
    match rows.into_iter().next() {
        Some(row) => PickSearchOutcome::Execute(row.target),
        None => PickSearchOutcome::EnterQuery(BarScope::SearchQuery { target }),
    }
}

/// Pure helper: initial highlighted row index when entering `scope` with `items`.
/// For `CommandScope::Spaces`, skips `"Current"` when another space exists so Enter switches right away.
pub fn initial_scope_sel(scope: &BarScope, items: &[FollowupItem]) -> usize {
    if *scope == BarScope::Command(CommandScope::Spaces)
        && let Some(idx) = items.iter().position(|it| matches!(it.target, FollowupTarget::Space(_)) && it.action_label != "Current")
    {
        return idx;
    }
    0
}

/// Pure helper: restores the picker highlight onto `prev_target` after backing out of `SearchQuery`.
pub fn restore_picker_sel(items: &[FollowupItem], prev_target: Option<SearchTarget>) -> usize {
    let Some(target) = prev_target else { return 0 };
    items
        .iter()
        .position(|it| it.target == FollowupTarget::PickSearch(target))
        .unwrap_or(0)
}

/// Built-in alternative search targets offered in `SearchPicker` (never duplicating the configured
/// default engine).
const SEARCH_TARGETS: [(&str, &str, &str); 5] = [
    ("DuckDuckGo", "https://duckduckgo.com/?q={}", "duckduckgo.com"),
    ("Google", "https://www.google.com/search?q={}", "google.com"),
    ("Kagi", "https://kagi.com/search?q={}", "kagi.com"),
    ("Wikipedia", "https://en.wikipedia.org/w/index.php?search={}", "wikipedia.org"),
    ("GitHub", "https://github.com/search?q={}", "github.com"),
];

fn site_info(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    SEARCH_TARGETS.into_iter().find(|(n, _, _)| n.eq_ignore_ascii_case(name))
}

/// Canonical host for a built-in `SearchTarget::Site` (used to look up cached site favicons).
pub fn site_host(name: &str) -> Option<&'static str> {
    site_info(name).map(|(_, _, host)| host)
}

/// Short label shown inside the locked scope chip in the bar header.
pub fn chip_label(scope: &BarScope, saved_query: &str, in_private: bool) -> String {
    match scope {
        BarScope::SearchPicker => {
            let kept = saved_query.trim();
            if kept.is_empty() {
                "Search".into()
            } else if kept.chars().count() > 22 {
                let head: String = kept.chars().take(21).collect();
                format!("“{head}…”")
            } else {
                format!("“{kept}”")
            }
        }
        BarScope::SearchQuery { target } => match target {
            SearchTarget::Split => "Split".into(),
            SearchTarget::Private => "Private".into(),
            SearchTarget::Site(name) => (*name).to_string(),
        },
        BarScope::Command(cmd) => match cmd {
            CommandScope::NewSpace => "New space".into(),
            CommandScope::RenameSpace { .. } => "Rename Space".into(),
            CommandScope::NewKeptFolder => "New kept folder".into(),
            CommandScope::NewRegularFolder => "New regular folder".into(),
            CommandScope::Appearance => "Colour & transparency".into(),
            CommandScope::SplitWith => "Split with".into(),
            CommandScope::NewTabInSplit => "New tab in split".into(),
            CommandScope::MoveTab => "Move tab".into(),
            CommandScope::DeleteSpace => {
                if in_private { "End private browsing".into() } else { "Delete space".into() }
            }
            CommandScope::ArchiveSpace { .. } => "Archive Space".into(),
            CommandScope::ArchivedSpaces => "Archived Spaces".into(),
            CommandScope::DeleteArchivedSpace(_) => "Delete permanently".into(),
            CommandScope::Zoom => "Zoom".into(),
            CommandScope::Spaces => "Switch space".into(),
            CommandScope::Extensions => "Extensions".into(),
            CommandScope::Settings => "Settings".into(),
            CommandScope::SettingEdit(key) => settings::find(key).map(|s| s.title).unwrap_or(key).into(),
            CommandScope::Shortcuts => "Shortcuts".into(),
            CommandScope::ShortcutEdit(id) => settings::shortcut_title(id).into(),
            CommandScope::ResetSettings => "Reset settings".into(),
        },
        BarScope::Space(_) => "Space".into(),
    }
}

/// Accessible name for the bar text field given the active scope.
pub fn field_label(scope: Option<&BarScope>, in_private: bool) -> String {
    let Some(sc) = scope else {
        return "Search or enter address".into();
    };
    match sc {
        BarScope::SearchPicker => "Choose where to search".into(),
        BarScope::SearchQuery { target } => match target {
            SearchTarget::Split => "Search in a split".into(),
            SearchTarget::Private => "Private search".into(),
            SearchTarget::Site(name) => format!("Search {name}"),
        },
        BarScope::Command(cmd) => match cmd {
            CommandScope::NewSpace => "New space name".into(),
            CommandScope::RenameSpace { .. } => "Rename Space".into(),
            CommandScope::NewKeptFolder => "New kept folder name".into(),
            CommandScope::NewRegularFolder => "New regular folder name".into(),
            CommandScope::Appearance => "Filter colour or transparency".into(),
            CommandScope::SplitWith => "Filter tabs to open beside".into(),
            CommandScope::NewTabInSplit => "Address or search to open beside".into(),
            CommandScope::MoveTab => "Filter space or tab move".into(),
            CommandScope::DeleteSpace => {
                if in_private { "Confirm ending private browsing".into() } else { "Confirm deleting this space".into() }
            }
            CommandScope::ArchiveSpace { .. } => "Confirm archiving this Space".into(),
            CommandScope::ArchivedSpaces => "Filter archived Spaces".into(),
            CommandScope::DeleteArchivedSpace(_) => "Confirm permanently deleting archived Space".into(),
            CommandScope::Zoom => "Filter zoom options".into(),
            CommandScope::Spaces => "Filter spaces".into(),
            CommandScope::Extensions => "Filter extensions".into(),
            CommandScope::Settings => "Filter settings".into(),
            CommandScope::SettingEdit(key) => format!("Edit {}", settings::find(key).map(|s| s.title).unwrap_or(key)),
            CommandScope::Shortcuts => "Filter keyboard shortcuts".into(),
            CommandScope::ShortcutEdit(id) => format!("Edit shortcut for {}", settings::shortcut_title(id)),
            CommandScope::ResetSettings => "Confirm resetting all settings to defaults".into(),
        },
        BarScope::Space(_) => "Find a page or action".into(),
    }
}

/// Placeholder text inside the follow-up input field for `scope`.
pub fn placeholder(scope: &BarScope, has_carried: bool) -> &'static str {
    match scope {
        BarScope::SearchPicker if has_carried => "Pick an engine to search…",
        BarScope::SearchPicker => "Pick an engine, or type e.g. wiki rust…",
        BarScope::SearchQuery { target } => match target {
            SearchTarget::Split => "Type a search to open beside…",
            SearchTarget::Private => "Type a private search…",
            SearchTarget::Site(_) => "Type your search…",
        },
        BarScope::Command(cmd) => match cmd {
            CommandScope::NewSpace => "Name this space…",
            CommandScope::RenameSpace { .. } => "Type a new Space name…",
            CommandScope::NewKeptFolder => "Name this kept folder…",
            CommandScope::NewRegularFolder => "Name this regular folder…",
            CommandScope::Appearance => "Colour, #hex, or transparency…",
            CommandScope::SplitWith => "Pick a tab to open beside…",
            CommandScope::NewTabInSplit => "Address or search to open beside…",
            CommandScope::MoveTab => "Choose a space or tab action…",
            CommandScope::DeleteSpace => "Press Enter to confirm, or Esc to cancel",
            CommandScope::ArchiveSpace { .. } => "Press Enter to archive, or Esc to cancel",
            CommandScope::ArchivedSpaces => "Filter by Space name",
            CommandScope::DeleteArchivedSpace(_) => "Type delete to confirm, or Esc to cancel",
            CommandScope::Zoom => "Zoom in, out, or actual size…",
            CommandScope::Spaces => "Filter spaces…",
            CommandScope::Extensions => "Pick an extension or manage…",
            CommandScope::Settings => "Filter any setting or key…",
            CommandScope::SettingEdit(key) => match settings::find(key).map(|s| s.kind) {
                Some(SettingKind::Enum(_)) => "Choose an option…",
                Some(SettingKind::StringList { .. }) => "Type a new item to add, or pick one to remove…",
                Some(SettingKind::SearchUrl) => "Pick a preset or type a URL with {}…",
                Some(SettingKind::Suggest) => "Type auto, off, or a suggest URL with {}…",
                Some(SettingKind::DownloadsFolder) => "Type a folder path, e.g. ~/Downloads…",
                Some(SettingKind::EndpointUrl) => "Type http://… or leave empty to clear…",
                Some(SettingKind::Minutes(_)) => "Choose, or type minutes (90, 3 h, never)…",
                _ => "Type a new value…",
            },
            CommandScope::Shortcuts => "Filter commands or keys…",
            CommandScope::ShortcutEdit(_) => "Type a chord (e.g. cmd+b), or choose unbind / reset…",
            CommandScope::ResetSettings => "Press Enter to reset, or Esc to cancel",
        },
        BarScope::Space(_) => "Find a page or action",
    }
}

/// Empty-state guidance line shown when a scope intentionally waits for the user to type before
/// offering a runnable Enter action.
pub fn empty_prompt(scope: &BarScope, default_name: &str) -> Option<String> {
    match scope {
        BarScope::SearchQuery { target } => Some(match target {
            SearchTarget::Split => format!("Type a search to open beside ({default_name})"),
            SearchTarget::Private => format!("Type a private search ({default_name})"),
            SearchTarget::Site(name) => format!("Type what to search on {name}"),
        }),
        BarScope::Command(CommandScope::NewTabInSplit) => Some("Type an address or search to open beside this tab".into()),
        BarScope::Command(CommandScope::NewKeptFolder) => Some("Type a name for this kept folder".into()),
        BarScope::Command(CommandScope::NewRegularFolder) => Some("Type a name for this regular folder".into()),
        _ => None,
    }
}

/// Footer hint verb shown for Tab when unscoped and no inline completion is active.
pub fn tab_hint(selected: Option<&Item>, query: &str, sel: usize) -> Option<&'static str> {
    let empty = query.trim().is_empty();
    if empty && sel == 0 {
        return Some("search engines");
    }
    if let Some(item) = selected
        && let Some(cmd) = command_scope_for_item(item)
    {
        return Some(match cmd {
            CommandScope::NewSpace | CommandScope::RenameSpace { .. } | CommandScope::NewKeptFolder | CommandScope::NewRegularFolder => "name",
            CommandScope::Appearance => "pick",
            CommandScope::DeleteSpace | CommandScope::ArchiveSpace { .. } | CommandScope::DeleteArchivedSpace(_) => "review",
            CommandScope::ArchivedSpaces => "open",
            CommandScope::NewTabInSplit => "open beside",
            CommandScope::Settings | CommandScope::SettingEdit(_) => "edit",
            CommandScope::Shortcuts | CommandScope::ShortcutEdit(_) => "rebind",
            CommandScope::ResetSettings => "review",
            CommandScope::Extensions if matches!(&item.target, Target::Mod(m) if m.starts_with("ext:")) => "all extensions",
            CommandScope::SplitWith | CommandScope::MoveTab | CommandScope::Zoom | CommandScope::Spaces | CommandScope::Extensions => "options",
        });
    }
    if let Some(item) = selected
        && item.kind == Kind::Space
    {
        return Some("options");
    }
    if empty {
        return Some("search engines");
    }
    None
}

/// Prefix / title-word-prefix match for `SearchPicker` targets (never fuzzy-matches subtitles so
/// typing words like `"rust"` or `"cats"` never hijacks onto `"Search privately"` or `"Split"`).
fn target_title_matches(q_lower: &str, item: &FollowupItem) -> bool {
    let title_lower = item.title.to_ascii_lowercase();
    if title_lower.starts_with(q_lower) {
        return true;
    }
    if item.target == FollowupTarget::PickSearch(SearchTarget::Site("GitHub")) && q_lower == "gh" {
        return true;
    }
    if item.target == FollowupTarget::PickSearch(SearchTarget::Site("DuckDuckGo")) && q_lower == "ddg" {
        return true;
    }
    title_lower
        .split_whitespace()
        .filter(|w| !matches!(*w, "in" | "a" | "search"))
        .any(|w| w.starts_with(q_lower))
}

/// Explicit engine/site keyword match for `<keyword> <words>` inside `SearchPicker` (full names
/// and well-known aliases only — never single letters or `"private"`/`"split"`, so typing
/// `"private browsing tips"` or `"k pricing"` searches directly instead of swallowing the first word).
fn explicit_site_keyword(head_lower: &str) -> Option<&'static str> {
    match head_lower {
        "google" => Some("Google"),
        "kagi" => Some("Kagi"),
        "wikipedia" | "wiki" => Some("Wikipedia"),
        "github" | "gh" => Some("GitHub"),
        "duckduckgo" | "ddg" => Some("DuckDuckGo"),
        _ => None,
    }
}

/// Builds the search target rows for `BarScope::SearchPicker` (entered via Tab on an empty bar).
/// Leads with alternative engines and reference sites (never duplicating the configured default
/// engine, since typing directly in the plain bar already searches it), followed by split and
/// private search modes when applicable.
pub fn search_picker_followups(
    filter: &str,
    carried_query: &str,
    default_name: &str,
    default_template: &str,
    in_private: bool,
    has_active_tab: bool,
) -> Vec<FollowupItem> {
    let default_host = url::host(default_template).unwrap_or_default().to_ascii_lowercase();
    let has_carried = !carried_query.trim().is_empty();
    let mut rows = Vec::with_capacity(8);

    // 1. Alternative engines & reference sites lead (skip the configured default engine so row 0
    //    is always a real choice, not a duplicate of typing in the plain bar).
    for (name, _tpl, host) in SEARCH_TARGETS {
        if name.eq_ignore_ascii_case(default_name) || (!default_host.is_empty() && (default_host == host || default_host.ends_with(&format!(".{host}")))) {
            continue;
        }
        rows.push(FollowupItem {
            kind: Kind::Search,
            title: name.to_string(),
            subtitle: host.to_string(),
            action_label: if has_carried { "Search" } else { "Select" },
            target: FollowupTarget::PickSearch(SearchTarget::Site(name)),
            badge: None,
            group: Some("SEARCH ON"),
            danger: false,
        });
    }

    // 2. Special search modes with the default engine (split and private).
    if has_active_tab {
        rows.push(FollowupItem {
            kind: Kind::Search,
            title: "Search in a split".into(),
            subtitle: format!("Open {default_name} results beside this tab"),
            action_label: if has_carried { "Open beside" } else { "Select" },
            target: FollowupTarget::PickSearch(SearchTarget::Split),
            badge: None,
            group: Some("OPEN AS"),
            danger: false,
        });
    }
    if !in_private {
        rows.push(FollowupItem {
            kind: Kind::Search,
            title: "Search privately".into(),
            subtitle: format!("Open {default_name} results in a private tab"),
            action_label: if has_carried { "Private" } else { "Select" },
            target: FollowupTarget::PickSearch(SearchTarget::Private),
            badge: None,
            group: Some("OPEN AS"),
            danger: false,
        });
    }

    let q = filter.trim();
    if q.is_empty() {
        return rows;
    }

    let q_lower = q.to_ascii_lowercase();
    // Prefix-match target titles ONLY (never fuzzy-match subtitles).
    let mut matched: Vec<FollowupItem> = rows
        .iter()
        .filter(|it| target_title_matches(&q_lower, it))
        .cloned()
        .collect();
    if !matched.is_empty() {
        // Keep a direct search fallback under matched targets so one-word queries like "go" or
        // "git" can still search the default engine instead of only selecting a target.
        matched.push(FollowupItem {
            kind: Kind::Search,
            title: format!("Search {default_name} for “{q}”"),
            subtitle: "Search directly".into(),
            action_label: "Search",
            target: FollowupTarget::Search(url::search_url(default_template, q)),
            badge: None,
            group: None,
            danger: false,
        });
        return matched;
    }

    // Check explicit "<site-keyword> <words>" (e.g. "kagi pricing" or "wiki rust async").
    if let Some((head, rest)) = q.split_once(char::is_whitespace) {
        let head_lower = head.to_ascii_lowercase();
        let rest = rest.trim();
        if !rest.is_empty()
            && let Some(site_name) = explicit_site_keyword(&head_lower)
        {
            return search_query_followups(SearchTarget::Site(site_name), rest, default_name, default_template);
        }
    }

    // Zero-dead-end fallback: typed words that don't start a target name search directly, preserving
    // every character the user typed.
    let mut out = vec![FollowupItem {
        kind: Kind::Search,
        title: format!("Search {default_name} for “{q}”"),
        subtitle: "Search directly".into(),
        action_label: "Search",
        target: FollowupTarget::Search(url::search_url(default_template, q)),
        badge: None,
        group: None,
        danger: false,
    }];
    if !in_private {
        out.push(FollowupItem {
            kind: Kind::Search,
            title: format!("Search {default_name} privately for “{q}”"),
            subtitle: "Open in a private tab".into(),
            action_label: "Private",
            target: FollowupTarget::SearchPrivate(url::search_url(default_template, q)),
            badge: None,
            group: None,
            danger: false,
        });
    }
    out
}

/// Builds the follow-up rows for `BarScope::SearchQuery { target }` as the user types their query.
/// Returns empty when `query` is blank (the bar shows a quiet prompt with no dead Enter row).
pub fn search_query_followups(
    target: SearchTarget,
    query: &str,
    default_name: &str,
    default_template: &str,
) -> Vec<FollowupItem> {
    let q = query.trim();
    if q.is_empty() {
        return vec![];
    }
    let (label, template, host, action_label) = match target {
        SearchTarget::Split => (
            default_name,
            default_template,
            format!("Open beside this tab · {default_name}"),
            "Open beside",
        ),
        SearchTarget::Private => (
            default_name,
            default_template,
            format!("Open in a private tab · {default_name}"),
            "Private",
        ),
        SearchTarget::Site(name) => {
            if let Some((n, tpl, h)) = site_info(name) {
                (n, tpl, h.to_string(), "Search")
            } else {
                (default_name, default_template, default_name.to_string(), "Search")
            }
        }
    };

    let built = url::search_url(template, q);
    let (title, ft) = match target {
        SearchTarget::Split => (format!("Search {label} in a split for “{q}”"), FollowupTarget::SearchSplit(built)),
        SearchTarget::Private => (format!("Search {label} privately for “{q}”"), FollowupTarget::SearchPrivate(built)),
        SearchTarget::Site(_) => (format!("Search {label} for “{q}”"), FollowupTarget::Search(built)),
    };
    vec![FollowupItem {
        kind: Kind::Search,
        title,
        subtitle: host,
        action_label,
        target: ft,
        badge: None,
        group: None,
        danger: false,
    }]
}

/// Builds follow-up rows for `CommandScope::NewTabInSplit` (type an address or search to open beside).
/// Returns empty when `query` is blank so Enter never targets a dead prompt row.
pub fn new_tab_in_split_followups(query: &str, default_name: &str, default_template: &str) -> Vec<FollowupItem> {
    let q = query.trim();
    if q.is_empty() {
        return vec![];
    }
    let row = match url::interpret(q) {
        Some(Typed::Url(u)) => FollowupItem {
            kind: Kind::Open,
            title: format!("Open {} in a split", url::display(&u)),
            subtitle: "Open beside this tab".into(),
            action_label: "Open beside",
            target: FollowupTarget::SearchSplit(u),
            badge: None,
            group: None,
            danger: false,
        },
        _ => FollowupItem {
            kind: Kind::Search,
            title: format!("Search {default_name} in a split for “{q}”"),
            subtitle: "Open beside this tab".into(),
            action_label: "Open beside",
            target: FollowupTarget::SearchSplit(url::search_url(default_template, q)),
            badge: None,
            group: None,
            danger: false,
        },
    };
    vec![row]
}

/// Builds the follow-up row for `CommandScope::NewSpace`, using `filter` as the space name
/// (capped to [`MAX_SPACE_NAME`] characters, noting trimming or duplicate names honestly).
pub fn new_space_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    let default_n = browser.spaces.iter().filter(|s| !s.private).count() + 1;
    let raw = filter.trim();
    let trimmed = raw.chars().count() > MAX_SPACE_NAME;
    let capped: String = raw.chars().take(MAX_SPACE_NAME).collect();
    let typed = capped.trim();
    let name = if typed.is_empty() { format!("Space {default_n}") } else { typed.to_string() };
    let duplicate = !typed.is_empty() && browser.spaces.iter().any(|s| !s.private && s.name.eq_ignore_ascii_case(&name));
    let subtitle = if typed.is_empty() {
        "Type a name above, or press Enter for the default".into()
    } else if trimmed && duplicate {
        format!("Trimmed to {MAX_SPACE_NAME} characters · “{name}” already exists")
    } else if trimmed {
        format!("Trimmed to {MAX_SPACE_NAME} characters")
    } else if duplicate {
        format!("A space named “{name}” already exists")
    } else {
        "New space, switched to immediately".into()
    };
    vec![FollowupItem {
        kind: Kind::Space,
        title: format!("Create space “{name}”"),
        subtitle,
        action_label: "Create",
        target: FollowupTarget::CreateSpace(name),
        badge: None,
        group: None,
        danger: false,
    }]
}

/// Builds the follow-up row for `CommandScope::RenameSpace`, aligning validation with Space
/// creation (trimming whitespace, rejecting empty names, capping to [`MAX_SPACE_NAME`] chars,
/// refusing private or missing spaces, and noting duplicate names honestly).
pub fn rename_space_followups(browser: &Browser, target: Option<SpaceId>, filter: &str) -> Vec<FollowupItem> {
    if browser.in_private() {
        return vec![FollowupItem {
            kind: Kind::Command,
            title: "Leave private browsing to rename a Space".into(),
            subtitle: "Return to the command bar".into(),
            action_label: "Back",
            target: FollowupTarget::Cancel,
            badge: Some("Protected"),
            group: None,
            danger: false,
        }];
    }
    let sid = target.unwrap_or(browser.active_space);
    let Some(sp) = browser.space(sid).filter(|s| !s.private) else {
        return vec![FollowupItem {
            kind: Kind::Command,
            title: "Space is no longer available".into(),
            subtitle: "Return to the command bar".into(),
            action_label: "Back",
            target: FollowupTarget::Cancel,
            badge: None,
            group: None,
            danger: false,
        }];
    };
    let raw = filter.trim();
    if raw.is_empty() {
        return vec![FollowupItem {
            kind: Kind::Space,
            title: format!("Type a new name for “{}”", sp.name),
            subtitle: "Space name cannot be empty · Esc to cancel".into(),
            action_label: "",
            target: FollowupTarget::Prompt,
            badge: None,
            group: None,
            danger: false,
        }];
    }
    let trimmed = raw.chars().count() > MAX_SPACE_NAME;
    let capped: String = raw.chars().take(MAX_SPACE_NAME).collect();
    let name = capped.trim().to_string();
    if name.is_empty() {
        return vec![FollowupItem {
            kind: Kind::Space,
            title: format!("Type a new name for “{}”", sp.name),
            subtitle: "Space name cannot be empty · Esc to cancel".into(),
            action_label: "",
            target: FollowupTarget::Prompt,
            badge: None,
            group: None,
            danger: false,
        }];
    }
    if name == sp.name {
        return vec![FollowupItem {
            kind: Kind::Space,
            title: format!("Already named “{name}”"),
            subtitle: "Type a different name, or Esc to cancel".into(),
            action_label: "",
            target: FollowupTarget::Prompt,
            badge: None,
            group: None,
            danger: false,
        }];
    }
    let duplicate = browser
        .spaces
        .iter()
        .any(|s| !s.private && s.id != sid && s.name.eq_ignore_ascii_case(&name));
    let subtitle = if trimmed && duplicate {
        format!("Trimmed to {MAX_SPACE_NAME} characters · “{name}” already exists")
    } else if trimmed {
        format!("Trimmed to {MAX_SPACE_NAME} characters")
    } else if duplicate {
        format!("Another space is already named “{name}”")
    } else {
        format!("Keeps tabs, folders, colour, and position")
    };
    vec![FollowupItem {
        kind: Kind::Space,
        title: format!("Rename “{}” to “{name}”", sp.name),
        subtitle,
        action_label: "Rename",
        target: FollowupTarget::RenameSpace { space: sid, name },
        badge: None,
        group: None,
        danger: false,
    }]
}

/// Builds the follow-up row for `CommandScope::NewKeptFolder` or `CommandScope::NewRegularFolder`,
/// validating non-empty unique names within the current space (capped to `MAX_FOLDER_NAME` chars).
pub fn new_folder_followups(browser: &Browser, kept: bool, filter: &str) -> Vec<FollowupItem> {
    let raw = filter.trim();
    if raw.is_empty() {
        return vec![];
    }
    let max = crate::model::MAX_FOLDER_NAME;
    let trimmed = raw.chars().count() > max;
    let capped: String = raw.chars().take(max).collect();
    let name = capped.trim().to_string();
    if name.is_empty() {
        return vec![];
    }
    let sp = browser.current();
    let duplicate = sp.folders.iter().any(|f| f.name.eq_ignore_ascii_case(&name));
    if duplicate {
        return vec![FollowupItem {
            kind: Kind::Command,
            title: format!("“{name}” already exists in {}", sp.name),
            subtitle: "Choose a different folder name".into(),
            action_label: "",
            target: FollowupTarget::Prompt,
            badge: None,
            group: None,
            danger: false,
        }];
    }
    let kind_word = if kept { "kept" } else { "regular" };
    let subtitle = if trimmed {
        format!("Trimmed to {max} characters · New {kind_word} folder in {}", sp.name)
    } else if kept {
        format!("New kept folder in {}", sp.name)
    } else {
        format!("New regular folder in {}", sp.name)
    };
    vec![FollowupItem {
        kind: Kind::Command,
        title: format!("Create {kind_word} folder “{name}”"),
        subtitle,
        action_label: "Create",
        target: FollowupTarget::CreateFolder { name, kept },
        badge: None,
        group: None,
        danger: false,
    }]
}

/// Builds the confirmation rows for `CommandScope::DeleteSpace`.
///
/// Safety invariant: **never** removes `Cancel` regardless of what is typed, and if the user types
/// anything other than `"delete"` / `"end"` or the space's name (for example `"no"`, `"cancel"`, or
/// `"del"`), puts **`Cancel` on row 0** so pressing Enter safely cancels instead of deleting.
pub fn delete_space_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    let sp = browser.current();
    let n = sp.pinned.len() + sp.tabs.len();
    let only_normal = !sp.private && browser.spaces.iter().filter(|s| !s.private).count() <= 1;
    if only_normal {
        return vec![FollowupItem {
            kind: Kind::Command,
            title: format!("“{}” is your only space", sp.name),
            subtitle: "Create another space before deleting this one".into(),
            action_label: "Back",
            target: FollowupTarget::Cancel,
            badge: Some("Protected"),
            group: None,
            danger: false,
        }];
    }
    let subtitle = if sp.private {
        format!("Closes {n} private tab{} and clears cookies", if n == 1 { "" } else { "s" })
    } else if n == 0 {
        "Empty space. Removes it immediately.".into()
    } else {
        format!("Closes {n} tab{} (⇧⌘T reopens them)", if n == 1 { "" } else { "s" })
    };
    let delete_row = FollowupItem {
        kind: Kind::Command,
        title: if sp.private { "End private browsing".into() } else { format!("Delete “{}”", sp.name) },
        subtitle,
        action_label: if sp.private { "End" } else { "Delete" },
        target: FollowupTarget::ConfirmDeleteSpace,
        badge: None,
        group: None,
        danger: true,
    };
    let q = filter.trim();
    let confirmed_text = q.is_empty()
        || q.eq_ignore_ascii_case("delete")
        || (sp.private && q.eq_ignore_ascii_case("end"))
        || q.eq_ignore_ascii_case(&sp.name);
    if confirmed_text {
        vec![delete_row, cancel_row(sp.private)]
    } else {
        vec![cancel_row(sp.private), delete_row]
    }
}

/// Builds follow-up rows for `CommandScope::SplitWith` (other open tabs of this space).
pub fn split_with_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    let active = browser.current().active;
    let mut tabs: Vec<_> = browser
        .current()
        .ordered()
        .filter(|t| Some(*t) != active)
        .filter_map(|t| browser.tab(t))
        .collect();
    tabs.sort_by_key(|t| std::cmp::Reverse(t.last_active));
    let mut rows: Vec<FollowupItem> = tabs
        .into_iter()
        .map(|t| FollowupItem {
            kind: Kind::Tab,
            title: t.label(),
            subtitle: url::display(&t.url),
            action_label: "Open beside",
            target: FollowupTarget::SplitWithTab(t.id),
            badge: None,
            group: None,
            danger: false,
        })
        .collect();
    if rows.is_empty() {
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: "New tab in split".into(),
            subtitle: "No other tabs in this space. Open a new page beside this one.".into(),
            action_label: "Open",
            target: FollowupTarget::Action(Action::NewTabInSplit),
            badge: None,
            group: None,
            danger: false,
        });
        return rows;
    }
    filter_followups(rows, filter)
}

/// Builds follow-up rows for `CommandScope::MoveTab`.
pub fn move_tab_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    let mut rows = vec![];
    if browser.current().active.is_some() {
        for sp in &browser.spaces {
            if sp.id != browser.active_space && sp.private == browser.in_private() {
                rows.push(FollowupItem {
                    kind: Kind::Space,
                    title: sp.name.clone(),
                    subtitle: String::new(),
                    action_label: "Move here",
                    target: FollowupTarget::Mod(format!("move-tab:{}", sp.id.0)),
                    badge: None,
                    group: Some("MOVE TO SPACE"),
                    danger: false,
                });
            }
        }
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: Action::MoveTabUp.title().into(),
            subtitle: "One slot up".into(),
            action_label: "Move",
            target: FollowupTarget::Action(Action::MoveTabUp),
            badge: None,
            group: Some("THIS SPACE"),
            danger: false,
        });
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: Action::MoveTabDown.title().into(),
            subtitle: "One slot down".into(),
            action_label: "Move",
            target: FollowupTarget::Action(Action::MoveTabDown),
            badge: None,
            group: Some("THIS SPACE"),
            danger: false,
        });
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: Action::PinTab.title().into(),
            subtitle: "Pin to top of sidebar".into(),
            action_label: "Toggle",
            target: FollowupTarget::Action(Action::PinTab),
            badge: None,
            group: Some("THIS SPACE"),
            danger: false,
        });
    }
    filter_followups(rows, filter)
}

/// Builds follow-up rows for `CommandScope::Zoom`.
pub fn zoom_followups(filter: &str) -> Vec<FollowupItem> {
    let rows = vec![
        FollowupItem {
            kind: Kind::Command,
            title: Action::ZoomIn.title().into(),
            subtitle: "Make page larger".into(),
            action_label: "Apply",
            target: FollowupTarget::Action(Action::ZoomIn),
            badge: Some("+"),
            group: None,
            danger: false,
        },
        FollowupItem {
            kind: Kind::Command,
            title: Action::ZoomOut.title().into(),
            subtitle: "Make page smaller".into(),
            action_label: "Apply",
            target: FollowupTarget::Action(Action::ZoomOut),
            badge: Some("−"),
            group: None,
            danger: false,
        },
        FollowupItem {
            kind: Kind::Command,
            title: Action::ZoomReset.title().into(),
            subtitle: "Reset page zoom to 100%".into(),
            action_label: "Apply",
            target: FollowupTarget::Action(Action::ZoomReset),
            badge: Some("100%"),
            group: None,
            danger: false,
        },
    ];
    filter_followups(rows, filter)
}

/// Builds follow-up rows for `CommandScope::Spaces`.
pub fn space_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    let mut rows: Vec<FollowupItem> = browser
        .spaces
        .iter()
        .filter(|s| !s.private)
        .map(|s| {
            let n = s.pinned.len() + s.tabs.len();
            let here = s.id == browser.active_space;
            FollowupItem {
                kind: Kind::Space,
                title: s.name.clone(),
                subtitle: format!("{n} tab{}", if n == 1 { "" } else { "s" }),
                action_label: if here { "Current" } else { "Switch" },
                target: FollowupTarget::Space(s.id),
                badge: None,
                group: None,
                danger: false,
            }
        })
        .collect();
    rows.push(FollowupItem {
        kind: Kind::Command,
        title: Action::NewSpace.title().into(),
        subtitle: "Create a new space".into(),
        action_label: "Create",
        target: FollowupTarget::Action(Action::NewSpace),
        badge: None,
        group: None,
        danger: false,
    });
    filter_followups(rows, filter)
}

/// True when `url` is a user-keepable page URL (excludes empty URLs and internal browser/app pages
/// such as `lointain://settings`, `lointain://history`, `chrome://…`, `about:…`, `data:…`, `blob:…`).
pub fn is_keepable_url(url: &str) -> bool {
    let t = url.trim();
    if t.is_empty() {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    !(url::is_internal(t)
        || lower.starts_with("chrome://")
        || lower.starts_with("chrome-extension://")
        || lower.starts_with("devtools://")
        || lower.starts_with("about:")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with("javascript:")
        || lower.starts_with("view-source:"))
}

/// Builds follow-up rows for `BarScope::Space(target)`: Space-specific actions (switch, keep
/// current page without duplicating or disturbing the original tab, move current regular tab;
/// or useful current-Space actions), followed by the Space's open regular tabs and kept links
/// (including closed kept links), all searchable by `filter`.
pub fn space_scope_followups(browser: &Browser, target: SpaceId, filter: &str) -> Vec<FollowupItem> {
    let Some(sp) = browser.space(target) else {
        return vec![FollowupItem {
            kind: Kind::Command,
            title: "Space is no longer available".into(),
            subtitle: "Return to the command bar".into(),
            action_label: "Back",
            target: FollowupTarget::Cancel,
            badge: None,
            group: None,
            danger: false,
        }];
    };
    if sp.private {
        return vec![FollowupItem {
            kind: Kind::Command,
            title: "Space is no longer available".into(),
            subtitle: "Return to the command bar".into(),
            action_label: "Back",
            target: FollowupTarget::Cancel,
            badge: None,
            group: None,
            danger: false,
        }];
    }

    let same_space = target == browser.active_space;
    let same_side = sp.private == browser.in_private();
    let active_id = browser.current().active;
    let active_tab = active_id.and_then(|id| browser.tab(id));
    let active_kind = active_id.and_then(|id| browser.current().tab_kind(id));

    let open_regular: Vec<&crate::model::Tab> = if same_side {
        sp.folders_in(Section::Regular)
            .flat_map(|f| f.tabs.iter())
            .chain(sp.tabs.iter())
            .filter_map(|id| browser.tab(*id))
            .filter(|t| t.open)
            .collect()
    } else {
        vec![]
    };
    let kept_links: Vec<&crate::model::Tab> = if same_side {
        sp.pinned
            .iter()
            .chain(sp.kept.iter())
            .chain(sp.folders_in(Section::Kept).flat_map(|f| f.tabs.iter()))
            .filter_map(|id| browser.tab(*id))
            .collect()
    } else {
        vec![]
    };

    let mut rows: Vec<FollowupItem> = Vec::with_capacity(4 + open_regular.len() + kept_links.len());

    if !same_space {
        let switch_sub = if !same_side {
            "Leave private browsing and switch Space".to_string()
        } else {
            match (open_regular.len(), kept_links.len()) {
                (0, 0) => "Empty Space".to_string(),
                (o, 0) => format!("{o} open tab{}", if o == 1 { "" } else { "s" }),
                (0, k) => format!("{k} kept link{}", if k == 1 { "" } else { "s" }),
                (o, k) => format!("{o} open · {k} kept"),
            }
        };
        rows.push(FollowupItem {
            kind: Kind::Space,
            title: format!("Switch to {}", sp.name),
            subtitle: switch_sub,
            action_label: "Switch",
            target: FollowupTarget::Space(target),
            badge: None,
            group: Some("ACTIONS"),
            danger: false,
        });
        if same_side
            && let Some(t) = active_tab
            && is_keepable_url(&t.url)
            && !browser.has_kept_url(target, &t.url)
        {
            rows.push(FollowupItem {
                kind: Kind::Command,
                title: format!("Keep this page in {}", sp.name),
                subtitle: url::display(&t.url),
                action_label: "Keep link",
                target: FollowupTarget::KeepCurrentInSpace(target),
                badge: None,
                group: Some("ACTIONS"),
                danger: false,
            });
        }
        if same_side
            && active_kind == Some(TabKind::Regular)
            && let Some(t) = active_tab
        {
            rows.push(FollowupItem {
                kind: Kind::Command,
                title: format!("Move this tab to {}", sp.name),
                subtitle: t.label(),
                action_label: "Move tab",
                target: FollowupTarget::MoveActiveTabToSpace(target),
                badge: None,
                group: Some("ACTIONS"),
                danger: false,
            });
        }
        if same_side {
            rows.push(FollowupItem {
                kind: Kind::Command,
                title: "Rename Space".into(),
                subtitle: format!("Rename {}", sp.name),
                action_label: "Rename",
                target: FollowupTarget::EnterScope(CommandScope::RenameSpace { space: Some(target), from_space_scope: true }),
                badge: None,
                group: Some("ACTIONS"),
                danger: false,
            });
        }
        if same_side && browser.can_archive_normal() {
            rows.push(FollowupItem {
                kind: Kind::Command,
                title: "Archive Space…".into(),
                subtitle: format!("Close tabs and stow {} out of view", sp.name),
                action_label: "Review",
                target: FollowupTarget::EnterScope(CommandScope::ArchiveSpace { space: Some(target), from_space_scope: true }),
                badge: None,
                group: Some("ACTIONS"),
                danger: false,
            });
        }
    } else {
        if same_side
            && let Some(t) = active_tab
            && is_keepable_url(&t.url)
            && !browser.has_kept_url(target, &t.url)
        {
            rows.push(FollowupItem {
                kind: Kind::Command,
                title: format!("Keep this page in {}", sp.name),
                subtitle: url::display(&t.url),
                action_label: "Keep link",
                target: FollowupTarget::KeepCurrentInSpace(target),
                badge: None,
                group: Some("ACTIONS"),
                danger: false,
            });
        }
        if same_side {
            rows.push(FollowupItem {
                kind: Kind::Command,
                title: "Rename Space".into(),
                subtitle: format!("Rename {}", sp.name),
                action_label: "Rename",
                target: FollowupTarget::EnterScope(CommandScope::RenameSpace { space: Some(target), from_space_scope: true }),
                badge: None,
                group: Some("ACTIONS"),
                danger: false,
            });
        }
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: Action::Appearance.title().into(),
            subtitle: format!("Change {}’s colour or glass", sp.name),
            action_label: "Customize",
            target: FollowupTarget::Action(Action::Appearance),
            badge: None,
            group: Some("ACTIONS"),
            danger: false,
        });
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: Action::NewKeptFolder.title().into(),
            subtitle: format!("Organize kept links in {}", sp.name),
            action_label: "Create",
            target: FollowupTarget::Action(Action::NewKeptFolder),
            badge: None,
            group: Some("ACTIONS"),
            danger: false,
        });
        if same_side {
            rows.push(FollowupItem {
                kind: Kind::Command,
                title: "Rename Space".into(),
                subtitle: format!("Rename {}", sp.name),
                action_label: "Rename",
                target: FollowupTarget::EnterScope(CommandScope::RenameSpace { space: Some(target), from_space_scope: true }),
                badge: None,
                group: Some("ACTIONS"),
                danger: false,
            });
        }
        if same_side && browser.can_archive_normal() {
            rows.push(FollowupItem {
                kind: Kind::Command,
                title: "Archive Space…".into(),
                subtitle: format!("Close tabs and stow {} out of view", sp.name),
                action_label: "Review",
                target: FollowupTarget::EnterScope(CommandScope::ArchiveSpace { space: Some(target), from_space_scope: true }),
                badge: None,
                group: Some("ACTIONS"),
                danger: false,
            });
        }
    }

    for t in open_regular {
        let disp = url::display(&t.url);
        let subtitle = match sp.folder_of(t.id) {
            Some(f) => format!("{} · {disp}", f.name),
            None => disp,
        };
        rows.push(FollowupItem {
            kind: Kind::Tab,
            title: t.label(),
            subtitle,
            action_label: "Switch to tab",
            target: FollowupTarget::SelectTab(t.id),
            badge: (same_space && sp.active == Some(t.id)).then_some("Active"),
            group: Some("OPEN TABS"),
            danger: false,
        });
    }

    for t in kept_links {
        let is_pinned = sp.pinned.contains(&t.id);
        let disp = url::display(if t.open { &t.url } else { t.original_url() });
        let subtitle = match (is_pinned, sp.folder_of(t.id)) {
            (true, _) => format!("Pinned · {disp}"),
            (false, Some(f)) => format!("{} · {disp}", f.name),
            (false, None) => disp,
        };
        let badge = if !t.open {
            Some("Closed")
        } else if is_pinned {
            Some("Pinned")
        } else {
            None
        };
        rows.push(FollowupItem {
            kind: Kind::Tab,
            title: t.label(),
            subtitle,
            action_label: if t.open { "Switch to tab" } else { "Open" },
            target: FollowupTarget::SelectTab(t.id),
            badge,
            group: Some("KEPT LINKS"),
            danger: false,
        });
    }

    filter_followups_limit(rows, filter, 32)
}

/// Builds confirmation rows for `CommandScope::ArchiveSpace`.
///
/// Safety invariants:
/// - Never archives inside private browsing, a private space, a missing space, or the final normal space.
/// - Always keeps `Cancel` present, and typing anything other than `""`, `"archive"`, or the space's
///   name puts `Cancel` on row 0 so pressing Enter safely cancels.
pub fn archive_space_followups(browser: &Browser, target: Option<SpaceId>, filter: &str) -> Vec<FollowupItem> {
    if browser.in_private() {
        return vec![FollowupItem {
            kind: Kind::Command,
            title: "Leave private browsing to archive a Space".into(),
            subtitle: "Return to the command bar".into(),
            action_label: "Back",
            target: FollowupTarget::Cancel,
            badge: Some("Protected"),
            group: None,
            danger: false,
        }];
    }
    let sid = target.unwrap_or(browser.active_space);
    let Some(sp) = browser.space(sid).filter(|s| !s.private) else {
        return vec![FollowupItem {
            kind: Kind::Command,
            title: "Space is no longer available".into(),
            subtitle: "Return to the command bar".into(),
            action_label: "Back",
            target: FollowupTarget::Cancel,
            badge: None,
            group: None,
            danger: false,
        }];
    };
    if !browser.can_archive_normal() {
        return vec![FollowupItem {
            kind: Kind::Command,
            title: format!("“{}” is your only space", sp.name),
            subtitle: "Create another space before archiving this one".into(),
            action_label: "Back",
            target: FollowupTarget::Cancel,
            badge: Some("Protected"),
            group: None,
            danger: false,
        }];
    }
    let archive_row = FollowupItem {
        kind: Kind::Command,
        title: format!("Archive “{}”", sp.name),
        subtitle: "Tabs will close, and unsaved edits may be lost".into(),
        action_label: "Archive",
        target: FollowupTarget::ConfirmArchiveSpace(sid),
        badge: None,
        group: None,
        danger: false,
    };
    let cancel = FollowupItem {
        kind: Kind::Command,
        title: "Cancel".into(),
        subtitle: format!("Keep {} active and return", sp.name),
        action_label: "Back",
        target: FollowupTarget::Cancel,
        badge: None,
        group: None,
        danger: false,
    };
    let q = filter.trim();
    let confirmed_text = q.is_empty() || q.eq_ignore_ascii_case("archive") || q.eq_ignore_ascii_case(&sp.name);
    if confirmed_text {
        vec![archive_row, cancel]
    } else {
        vec![cancel, archive_row]
    }
}

/// Builds searchable rows for `CommandScope::ArchivedSpaces` (most recently archived first).
/// Returns empty inside private browsing so private mode never accesses archived normal Spaces.
pub fn archived_spaces_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    if browser.in_private() {
        return vec![];
    }
    let q = filter.trim();
    if q.is_empty() {
        return browser
            .archived
            .iter()
            .rev()
            .map(|a| FollowupItem {
                kind: Kind::Space,
                title: a.name.clone(),
                subtitle: a.counts_label(),
                action_label: "Restore",
                target: FollowupTarget::RestoreArchivedSpace(a.id),
                badge: None,
                group: None,
                danger: false,
            })
            .collect();
    }
    let mut scored: Vec<(i64, usize, FollowupItem)> = browser
        .archived
        .iter()
        .rev()
        .enumerate()
        .filter_map(|(idx, a)| {
            let (s, _) = commands::score(q, &a.name)?;
            Some((
                s,
                idx,
                FollowupItem {
                    kind: Kind::Space,
                    title: a.name.clone(),
                    subtitle: a.counts_label(),
                    action_label: "Restore",
                    target: FollowupTarget::RestoreArchivedSpace(a.id),
                    badge: None,
                    group: None,
                    danger: false,
                },
            ))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, it)| it).collect()
}

/// Builds separate danger confirmation rows for `CommandScope::DeleteArchivedSpace(id)`.
///
/// Safety invariants:
/// - Never deletes inside private browsing or for a missing archive.
/// - Always keeps `Cancel` present and puts `Cancel` on row 0 by default (and for any non-confirming
///   text such as `"no"` or `"cancel"`), promoting `Delete permanently` to row 0 only when the user
///   explicitly types `"delete"` or the archived Space's name (or arrows/clicks it).
pub fn delete_archived_space_followups(browser: &Browser, id: ArchiveId, filter: &str) -> Vec<FollowupItem> {
    if browser.in_private() {
        return vec![FollowupItem {
            kind: Kind::Command,
            title: "Leave private browsing to manage archived Spaces".into(),
            subtitle: "Return to the command bar".into(),
            action_label: "Back",
            target: FollowupTarget::Cancel,
            badge: Some("Protected"),
            group: None,
            danger: false,
        }];
    }
    let Some(arch) = browser.archived_space(id) else {
        return vec![FollowupItem {
            kind: Kind::Command,
            title: "Archived Space is no longer available".into(),
            subtitle: "Return to Archived Spaces".into(),
            action_label: "Back",
            target: FollowupTarget::Cancel,
            badge: None,
            group: None,
            danger: false,
        }];
    };
    let cancel = FollowupItem {
        kind: Kind::Command,
        title: "Cancel".into(),
        subtitle: format!("Keep {} in Archived Spaces", arch.name),
        action_label: "Back",
        target: FollowupTarget::Cancel,
        badge: None,
        group: None,
        danger: false,
    };
    let delete_row = FollowupItem {
        kind: Kind::Command,
        title: format!("Delete “{}” permanently", arch.name),
        subtitle: "Removes Space permanently · Browsing history is unchanged".into(),
        action_label: "Delete",
        target: FollowupTarget::ConfirmDeleteArchivedSpace(id),
        badge: None,
        group: None,
        danger: true,
    };
    let q = filter.trim();
    if q.eq_ignore_ascii_case("delete") || q.eq_ignore_ascii_case(&arch.name) {
        vec![delete_row, cancel]
    } else {
        vec![cancel, delete_row]
    }
}

/// Builds follow-up rows for `CommandScope::Settings`: every `Config` parameter grouped by
/// section, plus Keyboard shortcuts and Reset settings to defaults.
pub fn settings_followups(cfg: &Config, filter: &str) -> Vec<FollowupItem> {
    let mut rows: Vec<(String, FollowupItem)> = Vec::with_capacity(settings::SETTINGS.len() + 2);
    for spec in settings::SETTINGS {
        let disp = settings::display_value(cfg, spec);
        let (action_label, target) = match spec.kind {
            SettingKind::Bool => {
                let on = matches!(settings::value_of(cfg, spec), TomlValue::Bool(true));
                (
                    if on { "Turn off" } else { "Turn on" },
                    FollowupTarget::SetConfig {
                        key: spec.key,
                        raw: if on { "false".into() } else { "true".into() },
                    },
                )
            }
            SettingKind::Enum(_) | SettingKind::Minutes(_) => ("Choose", FollowupTarget::EnterScope(CommandScope::SettingEdit(spec.key))),
            _ => ("Edit", FollowupTarget::EnterScope(CommandScope::SettingEdit(spec.key))),
        };
        let search_blob = format!("{} {} {} {} {}", spec.title, spec.key, disp, spec.keywords, spec.description);
        rows.push((
            search_blob,
            FollowupItem {
                kind: Kind::Command,
                title: spec.title.to_string(),
                subtitle: format!("{} · {disp}", spec.key),
                action_label,
                target,
                badge: match spec.kind {
                    SettingKind::Bool => Some(if matches!(settings::value_of(cfg, spec), TomlValue::Bool(true)) { "On" } else { "Off" }),
                    _ => None,
                },
                group: Some(spec.section.group_label()),
                danger: false,
            },
        ));
    }
    rows.push((
        "keyboard shortcuts keys.toml rebind hotkeys keybindings".into(),
        FollowupItem {
            kind: Kind::Command,
            title: "Keyboard shortcuts".into(),
            subtitle: "keys.toml · Rebind, unbind, or reset any shortcut".into(),
            action_label: "Browse",
            target: FollowupTarget::EnterScope(CommandScope::Shortcuts),
            badge: None,
            group: Some("SHORTCUTS"),
            danger: false,
        },
    ));
    rows.push((
        "reset settings defaults restore factory".into(),
        FollowupItem {
            kind: Kind::Command,
            title: "Reset settings to defaults".into(),
            subtitle: "Restore all config.toml settings (keeps extensions)".into(),
            action_label: "Review",
            target: FollowupTarget::EnterScope(CommandScope::ResetSettings),
            badge: None,
            group: Some("RESET"),
            danger: true,
        },
    ));
    filter_followups_with_blob(rows, filter, 64)
}

/// Builds follow-up rows for `CommandScope::SettingEdit(key)`.
pub fn setting_edit_followups(cfg: &Config, key: &'static str, filter: &str) -> Vec<FollowupItem> {
    let Some(spec) = settings::find(key) else {
        return vec![];
    };
    let q = filter.trim();
    let default_reset_row = || -> Option<FollowupItem> {
        let def = settings::default_value(spec);
        if settings::value_of(cfg, spec) == def {
            return None;
        }
        let def_raw = settings::raw_value(&def);
        let cur_disp = settings::display_value(cfg, spec);
        Some(FollowupItem {
            kind: Kind::Command,
            title: format!("Reset {} to default", spec.title),
            subtitle: format!("Currently {cur_disp}"),
            action_label: "Reset",
            target: FollowupTarget::SetConfig { key: spec.key, raw: def_raw },
            badge: None,
            group: Some("ACTIONS"),
            danger: false,
        })
    };
    match spec.kind {
        SettingKind::Bool => {
            let on = matches!(settings::value_of(cfg, spec), TomlValue::Bool(true));
            let mut rows = vec![
                FollowupItem {
                    kind: Kind::Command,
                    title: "On".into(),
                    subtitle: format!("{} = true", spec.key),
                    action_label: if on { "Current" } else { "Apply" },
                    target: FollowupTarget::SetConfig { key: spec.key, raw: "true".into() },
                    badge: if on { Some("Current") } else { None },
                    group: None,
                    danger: false,
                },
                FollowupItem {
                    kind: Kind::Command,
                    title: "Off".into(),
                    subtitle: format!("{} = false", spec.key),
                    action_label: if !on { "Current" } else { "Apply" },
                    target: FollowupTarget::SetConfig { key: spec.key, raw: "false".into() },
                    badge: if !on { Some("Current") } else { None },
                    group: None,
                    danger: false,
                },
            ];
            if let Some(reset) = default_reset_row() {
                rows.push(reset);
            }
            filter_followups(rows, q)
        }
        SettingKind::Enum(choices) => {
            let current = match settings::value_of(cfg, spec) {
                TomlValue::Str(s) => s,
                _ => String::new(),
            };
            let mut rows: Vec<FollowupItem> = choices
                .iter()
                .map(|(canon, label)| {
                    let active = current.eq_ignore_ascii_case(canon);
                    let raw = if canon.is_empty() { "none".to_string() } else { (*canon).to_string() };
                    FollowupItem {
                        kind: Kind::Command,
                        title: (*label).to_string(),
                        subtitle: if canon.is_empty() { format!("{} = \"\"", spec.key) } else { format!("{} = \"{canon}\"", spec.key) },
                        action_label: if active { "Current" } else { "Apply" },
                        target: FollowupTarget::SetConfig { key: spec.key, raw },
                        badge: if active { Some("Current") } else { None },
                        group: None,
                        danger: false,
                    }
                })
                .collect();
            if let Some(reset) = default_reset_row() {
                rows.push(reset);
            }
            filter_followups(rows, q)
        }
        SettingKind::Minutes(choices) => {
            let current = match settings::value_of(cfg, spec) {
                TomlValue::Int(n) => n,
                _ => 0,
            };
            let row = |minutes: u32, title: String, custom: bool| {
                let active = minutes == current;
                FollowupItem {
                    kind: Kind::Command,
                    title,
                    subtitle: format!("{} = {minutes}", spec.key),
                    action_label: if active { "Current" } else { "Apply" },
                    target: FollowupTarget::SetConfig { key: spec.key, raw: minutes.to_string() },
                    badge: if active { Some("Current") } else if custom { Some("Custom") } else { None },
                    group: None,
                    danger: false,
                }
            };
            let mut rows: Vec<FollowupItem> = choices.iter().map(|(minutes, label)| row(*minutes, (*label).to_string(), false)).collect();
            // A value from the file that is none of the choices is listed as it is, and current.
            if !choices.iter().any(|(m, _)| *m == current) {
                let at = choices.iter().position(|(m, _)| *m > current).unwrap_or(choices.len());
                rows.insert(at, row(current, settings::minutes_label(current), true));
            }
            if let Some(reset) = default_reset_row() {
                rows.push(reset);
            }
            // Typed minutes that are none of the rows ("90", "3 h") lead as their own row; words
            // that are no number of minutes narrow the choices, or say what is expected.
            match settings::parse_minutes(q) {
                Some(typed) if !q.is_empty() => {
                    let listed = rows.iter().position(|r| r.target == FollowupTarget::SetConfig { key: spec.key, raw: typed.to_string() } && r.group.is_none());
                    match listed {
                        Some(i) => vec![rows.remove(i)],
                        None => vec![row(typed, settings::minutes_label(typed), true)],
                    }
                }
                _ => {
                    let narrowed = filter_followups(rows, q);
                    if narrowed.is_empty() {
                        vec![FollowupItem {
                            kind: Kind::Command,
                            title: format!("Invalid value for {}", spec.key),
                            subtitle: "Type whole minutes (90), hours (3 h), or never".into(),
                            action_label: "Fix input",
                            target: FollowupTarget::Prompt,
                            badge: Some("Invalid"),
                            group: None,
                            danger: false,
                        }]
                    } else {
                        narrowed
                    }
                }
            }
        }
        SettingKind::Suggest => {
            let mut rows = Vec::new();
            let current = settings::value_of(cfg, spec);
            if !q.is_empty()
                && !matches!(q.to_ascii_lowercase().as_str(), "auto" | "true" | "on" | "off" | "false")
            {
                match settings::parse_value(spec, q) {
                    Ok(_) => rows.push(FollowupItem {
                        kind: Kind::Command,
                        title: format!("Use custom suggest URL “{q}”"),
                        subtitle: format!("{} = \"{q}\"", spec.key),
                        action_label: "Save",
                        target: FollowupTarget::SetConfig { key: spec.key, raw: q.to_string() },
                        badge: Some("Custom"),
                        group: Some("CUSTOM"),
                        danger: false,
                    }),
                    Err(err) => rows.push(FollowupItem {
                        kind: Kind::Command,
                        title: format!("Invalid suggest value “{q}”"),
                        subtitle: err,
                        action_label: "Keep typing",
                        target: FollowupTarget::Prompt,
                        badge: Some("Invalid"),
                        group: Some("CUSTOM"),
                        danger: false,
                    }),
                }
            }
            let is_auto = current == TomlValue::Bool(true);
            let is_off = current == TomlValue::Bool(false);
            let presets = vec![
                FollowupItem {
                    kind: Kind::Command,
                    title: "Auto (built-in for DuckDuckGo, Google, Kagi)".into(),
                    subtitle: "search.suggest = true".into(),
                    action_label: if is_auto { "Current" } else { "Apply" },
                    target: FollowupTarget::SetConfig { key: spec.key, raw: "auto".into() },
                    badge: if is_auto { Some("Current") } else { None },
                    group: Some("MODES"),
                    danger: false,
                },
                FollowupItem {
                    kind: Kind::Command,
                    title: "Off".into(),
                    subtitle: "search.suggest = false".into(),
                    action_label: if is_off { "Current" } else { "Apply" },
                    target: FollowupTarget::SetConfig { key: spec.key, raw: "off".into() },
                    badge: if is_off { Some("Current") } else { None },
                    group: Some("MODES"),
                    danger: false,
                },
            ];
            if q.is_empty() || matches!(q.to_ascii_lowercase().as_str(), "auto" | "true" | "on" | "off" | "false") {
                rows.extend(filter_followups(presets, q));
            } else {
                rows.extend(presets);
            }
            rows
        }
        SettingKind::StringList { min_items, item_noun, .. } => {
            let current = match settings::value_of(cfg, spec) {
                TomlValue::StrArray(v) => v,
                _ => vec![],
            };
            let mut rows = Vec::new();
            if !q.is_empty() {
                let mut candidate = current.clone();
                candidate.push(q.to_string());
                let json_list = serde_json::to_string(&candidate).unwrap_or_default();
                match settings::parse_value(spec, &json_list) {
                    Ok(_) => rows.push(FollowupItem {
                        kind: Kind::Command,
                        title: format!("Add {item_noun} “{q}”"),
                        subtitle: format!("{} ({} total)", spec.key, candidate.len()),
                        action_label: "Add",
                        target: FollowupTarget::SetConfig { key: spec.key, raw: json_list },
                        badge: Some("Add"),
                        group: Some("ADD NEW"),
                        danger: false,
                    }),
                    Err(err) => rows.push(FollowupItem {
                        kind: Kind::Command,
                        title: format!("Cannot add “{q}”"),
                        subtitle: err,
                        action_label: "Fix input",
                        target: FollowupTarget::Prompt,
                        badge: Some("Invalid"),
                        group: Some("ADD NEW"),
                        danger: false,
                    }),
                }
            }
            for (idx, item) in current.iter().enumerate() {
                if current.len() <= min_items {
                    rows.push(FollowupItem {
                        kind: Kind::Command,
                        title: item.clone(),
                        subtitle: format!("At least {min_items} {item_noun} required"),
                        action_label: "Keep",
                        target: FollowupTarget::Prompt,
                        badge: Some("Protected"),
                        group: Some("CURRENT ITEMS"),
                        danger: false,
                    });
                } else {
                    let mut without = current.clone();
                    without.remove(idx);
                    let json_list = serde_json::to_string(&without).unwrap_or_default();
                    rows.push(FollowupItem {
                        kind: Kind::Command,
                        title: format!("Remove “{item}”"),
                        subtitle: format!("From {}", spec.key),
                        action_label: "Remove",
                        target: FollowupTarget::SetConfig { key: spec.key, raw: json_list },
                        badge: None,
                        group: Some("CURRENT ITEMS"),
                        danger: true,
                    });
                }
            }
            if current.is_empty() && q.is_empty() {
                rows.push(FollowupItem {
                    kind: Kind::Command,
                    title: format!("No {item_noun}s configured"),
                    subtitle: format!("Type a {item_noun} above and press Enter to add it"),
                    action_label: "Keep typing",
                    target: FollowupTarget::Prompt,
                    badge: None,
                    group: None,
                    danger: false,
                });
            }
            if q.is_empty()
                && let Some(reset) = default_reset_row()
            {
                rows.push(reset);
            }
            rows
        }
        SettingKind::Text { .. }
        | SettingKind::NonEmptyText { .. }
        | SettingKind::SearchUrl
        | SettingKind::DownloadsFolder
        | SettingKind::EndpointUrl => {
            let mut rows = Vec::new();
            let cur_disp = settings::display_value(cfg, spec);
            if !q.is_empty() {
                match settings::parse_value(spec, q) {
                    Ok(_) => rows.push(FollowupItem {
                        kind: Kind::Command,
                        title: format!("Set {} to “{q}”", spec.title),
                        subtitle: format!("{} · currently {cur_disp}", spec.key),
                        action_label: "Save",
                        target: FollowupTarget::SetConfig { key: spec.key, raw: q.to_string() },
                        badge: None,
                        group: Some("NEW VALUE"),
                        danger: false,
                    }),
                    Err(err) => rows.push(FollowupItem {
                        kind: Kind::Command,
                        title: format!("Invalid value for {}", spec.key),
                        subtitle: err,
                        action_label: "Fix input",
                        target: FollowupTarget::Prompt,
                        badge: Some("Invalid"),
                        group: Some("NEW VALUE"),
                        danger: false,
                    }),
                }
            } else if matches!(spec.kind, SettingKind::Text { .. } | SettingKind::EndpointUrl) {
                rows.push(FollowupItem {
                    kind: Kind::Command,
                    title: format!("Clear {}", spec.title),
                    subtitle: format!("{} = \"\" (currently {cur_disp})", spec.key),
                    action_label: "Clear",
                    target: FollowupTarget::SetConfig { key: spec.key, raw: String::new() },
                    badge: None,
                    group: Some("ACTIONS"),
                    danger: false,
                });
            }

            // Offer curated search presets directly when editing search.name or search.url.
            if matches!(spec.key, "search.name" | "search.url") {
                for p in SEARCH_PRESETS {
                    let active = cfg.search.url.eq_ignore_ascii_case(p.url);
                    if !q.is_empty()
                        && !p.name.to_ascii_lowercase().contains(&q.to_ascii_lowercase())
                        && !p.host.to_ascii_lowercase().contains(&q.to_ascii_lowercase())
                    {
                        continue;
                    }
                    rows.push(FollowupItem {
                        kind: Kind::Command,
                        title: p.name.to_string(),
                        subtitle: p.url.to_string(),
                        action_label: if active { "Current" } else { "Use preset" },
                        target: FollowupTarget::SetSearchPreset { name: p.name, url: p.url },
                        badge: if active { Some("Current") } else { Some("Preset") },
                        group: Some("SEARCH PRESETS"),
                        danger: false,
                    });
                }
            }

            let def = settings::default_value(spec);
            if settings::value_of(cfg, spec) != def {
                let def_raw = settings::raw_value(&def);
                rows.push(FollowupItem {
                    kind: Kind::Command,
                    title: format!("Reset {} to default", spec.title),
                    subtitle: format!("Currently {cur_disp}"),
                    action_label: "Reset",
                    target: FollowupTarget::SetConfig { key: spec.key, raw: def_raw },
                    badge: None,
                    group: Some("ACTIONS"),
                    danger: false,
                });
            }
            if rows.is_empty() {
                rows.push(FollowupItem {
                    kind: Kind::Command,
                    title: format!("Current: {cur_disp}"),
                    subtitle: spec.description.to_string(),
                    action_label: "Keep typing",
                    target: FollowupTarget::Prompt,
                    badge: None,
                    group: None,
                    danger: false,
                });
            }
            rows
        }
    }
}

/// Builds follow-up rows for `CommandScope::Shortcuts`: every bindable command and its current chord.
pub fn shortcuts_followups(keymap: &Keymap, filter: &str) -> Vec<FollowupItem> {
    let mut rows: Vec<(String, FollowupItem)> = Vec::new();
    for (id, title) in settings::all_shortcut_commands() {
        let glyphs = keymap.hint(id);
        let chords_text: Vec<String> = keymap.chords(id).into_iter().map(|c| c.text()).collect();
        let shown = if glyphs.is_empty() { "Unbound".to_string() } else { glyphs };
        let blob = format!("{title} {id} {shown} {}", chords_text.join(" "));
        rows.push((
            blob,
            FollowupItem {
                kind: Kind::Command,
                title: title.to_string(),
                subtitle: format!("{id} · {shown}"),
                action_label: "Rebind",
                target: FollowupTarget::EnterScope(CommandScope::ShortcutEdit(id)),
                badge: None,
                group: Some("KEYBOARD SHORTCUTS"),
                danger: false,
            },
        ));
    }
    rows.push((
        "reset all shortcuts defaults restore keys".into(),
        FollowupItem {
            kind: Kind::Command,
            title: "Reset all shortcuts to defaults".into(),
            subtitle: "Removes all custom overrides from keys.toml".into(),
            action_label: "Reset all",
            target: FollowupTarget::ResetAllShortcuts,
            badge: None,
            group: Some("RESET"),
            danger: true,
        },
    ));
    filter_followups_with_blob(rows, filter, 80)
}

/// Builds follow-up rows for `CommandScope::ShortcutEdit(id)`.
pub fn shortcut_edit_followups(keymap: &Keymap, id: &'static str, filter: &str) -> Vec<FollowupItem> {
    let title = settings::shortcut_title(id);
    let q = filter.trim();
    let mut rows = Vec::new();
    if !q.is_empty() && !matches!(q.to_ascii_lowercase().as_str(), "unbind" | "clear" | "reset") {
        let parts: Vec<&str> = q.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let mut parsed: Result<Vec<Chord>, String> = Ok(Vec::with_capacity(parts.len()));
        for p in &parts {
            match Chord::parse(p) {
                Ok(c) if settings::is_macos_reserved_chord(&c) => {
                    parsed = Err(format!("{} is reserved by macOS", c.glyphs()));
                    break;
                }
                Ok(c) => {
                    if let Ok(ref mut list) = parsed {
                        list.push(c);
                    }
                }
                Err(e) => {
                    parsed = Err(e);
                    break;
                }
            }
        }
        match parsed {
            Ok(chords) if !chords.is_empty() => {
                let glyphs: Vec<String> = chords.iter().map(|c| c.glyphs()).collect();
                let texts: Vec<String> = chords.iter().map(|c| c.text()).collect();
                let conflict = chords.iter().find_map(|c| {
                    keymap.lookup(c).filter(|other| *other != id).map(|other| (c.glyphs(), other))
                });
                if let Some((cg, other)) = conflict {
                    let other_title = settings::shortcut_title(other);
                    rows.push(FollowupItem {
                        kind: Kind::Command,
                        title: format!("Replace {other_title} and bind {title} to {}", glyphs.join(" / ")),
                        subtitle: format!("{cg} is currently used by {other_title}"),
                        action_label: "Replace",
                        target: FollowupTarget::SetShortcut { id, chords: Some(texts), replace: true },
                        badge: Some("Conflict"),
                        group: Some("NEW SHORTCUT"),
                        danger: true,
                    });
                } else {
                    rows.push(FollowupItem {
                        kind: Kind::Command,
                        title: format!("Bind {title} to {}", glyphs.join(" / ")),
                        subtitle: format!("{id} = {}", texts.join(", ")),
                        action_label: "Save",
                        target: FollowupTarget::SetShortcut { id, chords: Some(texts), replace: false },
                        badge: None,
                        group: Some("NEW SHORTCUT"),
                        danger: false,
                    });
                }
            }
            Ok(_) => {}
            Err(err) => {
                rows.push(FollowupItem {
                    kind: Kind::Command,
                    title: format!("Invalid chord “{q}”"),
                    subtitle: format!("{err} (example: cmd+b, ctrl+shift+k, f5)"),
                    action_label: "Keep typing",
                    target: FollowupTarget::Prompt,
                    badge: Some("Invalid"),
                    group: Some("NEW SHORTCUT"),
                    danger: false,
                });
            }
        }
    }
    let current = keymap.hint(id);
    if q.is_empty() || "unbind".starts_with(&q.to_ascii_lowercase()) || "clear".starts_with(&q.to_ascii_lowercase()) {
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: format!("Unbind {title}"),
            subtitle: if current.is_empty() { "Already unbound".into() } else { format!("Clears {current}") },
            action_label: "Unbind",
            target: FollowupTarget::SetShortcut { id, chords: Some(vec![]), replace: false },
            badge: None,
            group: Some("ACTIONS"),
            danger: false,
        });
    }
    if q.is_empty() || "reset".starts_with(&q.to_ascii_lowercase()) {
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: format!("Reset {title} to default"),
            subtitle: format!("Removes custom override for {id}"),
            action_label: "Reset",
            target: FollowupTarget::SetShortcut { id, chords: None, replace: false },
            badge: None,
            group: Some("ACTIONS"),
            danger: false,
        });
    }
    rows
}

/// Builds confirmation rows for `CommandScope::ResetSettings`.
/// Safety invariant: Cancel is always present, and typing anything other than `""` or `"reset"`
/// puts Cancel on row 0 so pressing Enter never resets accidentally.
pub fn reset_settings_followups(filter: &str) -> Vec<FollowupItem> {
    let reset_row = FollowupItem {
        kind: Kind::Command,
        title: "Reset all settings to defaults".into(),
        subtitle: "Restores every config.toml parameter (keeps extensions)".into(),
        action_label: "Reset",
        target: FollowupTarget::ConfirmResetSettings,
        badge: None,
        group: None,
        danger: true,
    };
    let cancel = FollowupItem {
        kind: Kind::Command,
        title: "Cancel".into(),
        subtitle: "Keep your current settings".into(),
        action_label: "Back",
        target: FollowupTarget::Cancel,
        badge: None,
        group: None,
        danger: false,
    };
    let q = filter.trim();
    if q.is_empty() || q.eq_ignore_ascii_case("reset") {
        vec![reset_row, cancel]
    } else {
        vec![cancel, reset_row]
    }
}

fn filter_followups_with_blob(rows: Vec<(String, FollowupItem)>, filter: &str, limit: usize) -> Vec<FollowupItem> {
    let q = filter.trim();
    if q.is_empty() {
        return rows.into_iter().take(limit).map(|(_, it)| it).collect();
    }
    let mut scored: Vec<(i64, usize, FollowupItem)> = rows
        .into_iter()
        .enumerate()
        .filter_map(|(idx, (blob, it))| {
            let (s, _) = commands::score(q, &blob)?;
            Some((s, idx, it))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(limit).map(|(_, _, it)| it).collect()
}

fn cancel_row(in_private: bool) -> FollowupItem {
    FollowupItem {
        kind: Kind::Command,
        title: "Cancel".into(),
        subtitle: if in_private {
            "Stay in private browsing".into()
        } else {
            "Keep this space and return".into()
        },
        action_label: "Back",
        target: FollowupTarget::Cancel,
        badge: None,
        group: None,
        danger: false,
    }
}

/// Filters `rows` by `filter` using the command bar's own scorer, preserving order on ties.
pub fn filter_followups(rows: Vec<FollowupItem>, filter: &str) -> Vec<FollowupItem> {
    filter_followups_limit(rows, filter, 12)
}

fn filter_followups_limit(rows: Vec<FollowupItem>, filter: &str, limit: usize) -> Vec<FollowupItem> {
    let q = filter.trim();
    if q.is_empty() {
        return rows.into_iter().take(limit).collect();
    }
    let mut scored: Vec<(i64, usize, FollowupItem)> = rows
        .into_iter()
        .enumerate()
        .filter_map(|(idx, it)| {
            let text = format!("{} {} {}", it.title, it.subtitle, it.badge.unwrap_or(""));
            let (s, _) = commands::score(q, &text)?;
            Some((s, idx, it))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(limit).map(|(_, _, it)| it).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{Sources, rank};
    use proptest::prelude::*;

    fn sample_browser() -> Browser {
        let mut b = Browser::first_run(&["Personal".into(), "Work".into()]);
        let sp = b.active_space;
        let t1 = b.new_tab(sp, "https://example.com").unwrap();
        b.tab_mut(t1).unwrap().title = "Example".into();
        let t2 = b.new_tab(sp, "https://docs.rs").unwrap();
        b.tab_mut(t2).unwrap().title = "Docs.rs".into();
        b
    }

    fn rank_one(b: &Browser, q: &str) -> Vec<Item> {
        let src = Sources {
            browser: b,
            history: &[],
            mods: &[],
            search_template: "https://duckduckgo.com/?q={}",
            search_name: "DuckDuckGo",
            preview_pdfs: true,
        };
        rank(q, &src)
    }

    #[test]
    fn enter_scope_acts_on_selected_followup_command_or_empty_bar() {
        let b = sample_browser();

        // Empty bar at sel 0 -> always enters SearchPicker AND stays VisualMode::Neutral even if
        // row 0 is a command in an empty space (F6).
        let empty_rows = rank_one(&b, "");
        let (sc, saved) = enter_scope(None, empty_rows.first(), "", 0, false).expect("empty bar enters search picker");
        assert_eq!(sc, BarScope::SearchPicker);
        assert_eq!(saved, "");
        let ns_row = rank_one(&b, "new space").into_iter().next().unwrap();
        assert_eq!(visual_mode(None, Some(&ns_row), "", 0), VisualMode::Neutral);
        assert_eq!(visual_mode(None, Some(&ns_row), "", 5), VisualMode::Command);
        assert_eq!(visual_mode(Some(&BarScope::Command(CommandScope::DeleteSpace)), None, "", 0), VisualMode::Danger);

        // Empty bar after arrowing down (sel > 0) to a follow-up Command -> enters that Command's scope!
        let (sc_cmd, _) = enter_scope(None, Some(&ns_row), "", 5, false).expect("arrowed command enters scope on empty bar");
        assert_eq!(sc_cmd, BarScope::Command(CommandScope::NewSpace));

        // Typed search query -> refused on Tab.
        let rows = rank_one(&b, "rust async");
        assert_eq!(rows[0].kind, Kind::Search);
        assert_eq!(enter_scope(None, rows.first(), "rust async", 0, false), None);
        assert_eq!(tab_hint(rows.first(), "rust async", 0), None);

        // One-step command ("reload") -> refused on Tab (no pointless step!).
        let reload_rows = rank_one(&b, "reload");
        assert_eq!(reload_rows[0].kind, Kind::Command);
        assert_eq!(enter_scope(None, reload_rows.first(), "reload", 0, false), None);
        assert_eq!(tab_hint(reload_rows.first(), "reload", 0), None);

        // Follow-up command ("new space") -> enters CommandScope::NewSpace even when not row 0.
        let new_rows = rank_one(&b, "new");
        let (idx, ns_item) = new_rows.iter().enumerate().find(|(_, r)| r.target == Target::Action(Action::NewSpace)).unwrap();
        let (sc, saved) = enter_scope(None, Some(ns_item), "new", idx, false).expect("arrowed command enters scope");
        assert_eq!(sc, BarScope::Command(CommandScope::NewSpace));
        assert_eq!(saved, "new");
        assert_eq!(tab_hint(Some(ns_item), "new", idx), Some("name"));

        // Refused when inline completion is active or already scoped.
        assert_eq!(enter_scope(None, Some(ns_item), "gi", 0, true), None);
        assert_eq!(enter_scope(Some(&sc), Some(ns_item), "x", 0, false), None);

        // Refused for URL (Kind::Open) or Tab (Kind::Tab) when query is non-empty.
        let url_rows = rank_one(&b, "github.com");
        assert_eq!(enter_scope(None, url_rows.first(), "github.com", 0, false), None);
        let tab_rows = rank_one(&b, "docs");
        assert_eq!(enter_scope(None, tab_rows.first(), "docs", 0, false), None);
    }

    #[test]
    fn search_picker_keywords_require_full_names_and_esc_keeps_typed_text() {
        let rows = search_picker_followups("", "", "DuckDuckGo", "https://duckduckgo.com/?q={}", false, true);
        assert_eq!(rows[0].title, "Google");
        assert!(rows.iter().all(|r| r.title != "DuckDuckGo"));

        // Non-target words and ambiguous phrases never get swallowed as keywords.
        for q in ["rust", "cats", "private browsing tips", "k pricing", "g rust"] {
            let out = search_picker_followups(q, "", "DuckDuckGo", "https://duckduckgo.com/?q={}", false, true);
            assert!(
                matches!(&out[0].target, FollowupTarget::Search(u) if u.starts_with("https://duckduckgo.com/?q=")),
                "{q:?} must search directly on default engine, got {:?}",
                out[0]
            );
        }

        // Explicit full engine/site keywords search that site directly.
        let kagi_q = search_picker_followups("kagi pricing", "", "DuckDuckGo", "https://duckduckgo.com/?q={}", false, true);
        assert_eq!(kagi_q[0].target, FollowupTarget::Search("https://kagi.com/search?q=pricing".into()));
        let wiki_q = search_picker_followups("wiki rust async", "", "DuckDuckGo", "https://duckduckgo.com/?q={}", false, true);
        assert_eq!(wiki_q[0].target, FollowupTarget::Search("https://en.wikipedia.org/w/index.php?search=rust+async".into()));

        // One-word prefix of a target name ("go") keeps direct search as a fallback row underneath (F10).
        let go_rows = search_picker_followups("go", "", "DuckDuckGo", "https://duckduckgo.com/?q={}", false, true);
        assert_eq!(go_rows[0].title, "Google");
        assert!(matches!(&go_rows[1].target, FollowupTarget::Search(u) if u == "https://duckduckgo.com/?q=go"));

        // Esc from SearchPicker with typed filter text keeps that text in the plain bar.
        let (next, restored, _) = pop_scope(Some(&BarScope::SearchPicker), "private browsing tips", "").unwrap();
        assert_eq!(next, None);
        assert_eq!(restored, "private browsing tips");

        // Empty SearchQuery returns no dead Enter row.
        assert!(search_query_followups(SearchTarget::Site("Wikipedia"), "", "DuckDuckGo", "https://duckduckgo.com/?q={}").is_empty());
    }

    #[test]
    fn delete_space_never_deletes_on_no_and_always_keeps_cancel() {
        let b = sample_browser();
        let empty = delete_space_followups(&b, "");
        assert_eq!(empty[0].target, FollowupTarget::ConfirmDeleteSpace);
        assert_eq!(empty[1].target, FollowupTarget::Cancel);

        for typed in ["no", "del", "cancel", "stop", "xyz"] {
            let rows = delete_space_followups(&b, typed);
            assert!(rows.iter().any(|r| r.target == FollowupTarget::Cancel), "Cancel missing for {typed:?}");
            assert_eq!(rows[0].target, FollowupTarget::Cancel, "typing {typed:?} must put Cancel on row 0, not Delete");
        }

        for confirm in ["delete", "Personal"] {
            let rows = delete_space_followups(&b, confirm);
            assert_eq!(rows[0].target, FollowupTarget::ConfirmDeleteSpace);
            assert_eq!(rows[1].target, FollowupTarget::Cancel);
        }

        let solo = Browser::new("Personal");
        let del_solo = delete_space_followups(&solo, "delete");
        assert!(del_solo.iter().all(|r| r.target != FollowupTarget::ConfirmDeleteSpace));
    }

    #[test]
    fn command_followups_note_trimming_duplicates_and_clean_labels() {
        let b = sample_browser();
        let long = "a".repeat(75);
        let ns_long = new_space_followups(&b, &long);
        assert_eq!(ns_long[0].target, FollowupTarget::CreateSpace("a".repeat(MAX_SPACE_NAME)));
        assert!(ns_long[0].subtitle.contains("Trimmed to 40"));

        let ns_dup = new_space_followups(&b, "work");
        assert!(ns_dup[0].subtitle.contains("already exists"));

        let sp_rows = space_followups(&b, "");
        assert_eq!(initial_scope_sel(&BarScope::Command(CommandScope::Spaces), &sp_rows), 1);
        assert_eq!(sp_rows[1].title, "Work");

        assert!(new_tab_in_split_followups("", "DuckDuckGo", "https://duckduckgo.com/?q={}").is_empty());
        let nts_url = new_tab_in_split_followups("example.com", "DuckDuckGo", "https://duckduckgo.com/?q={}");
        assert_eq!(nts_url[0].target, FollowupTarget::SearchSplit("https://example.com".into()));
    }

    #[test]
    fn settings_and_shortcuts_scopes_cover_all_parameters_and_pop_cleanly() {
        let cfg = Config::default();
        let km = Keymap::default();

        // Settings scope lists all 22 Config keys + Shortcuts + Reset.
        let rows = settings_followups(&cfg, "");
        assert_eq!(rows.len(), settings::SETTINGS.len() + 2);
        for spec in settings::SETTINGS {
            assert!(
                rows.iter().any(|r| r.title == spec.title),
                "Settings scope missing {}",
                spec.key
            );
        }

        // Filtering by canonical dot-key finds the exact setting.
        let filtered = settings_followups(&cfg, "downloads.preview_pdfs");
        assert_eq!(filtered[0].title, "Preview PDFs in Lointain");
        assert_eq!(
            filtered[0].target,
            FollowupTarget::SetConfig { key: "downloads.preview_pdfs", raw: "false".into() }
        );

        // Nested SettingEdit -> Settings -> unscoped in exactly 2 pops, preserving saved_query.
        let edit_sc = BarScope::Command(CommandScope::SettingEdit("pages.scheme"));
        let (p1, i1, k1) = pop_scope(Some(&edit_sc), "da", "settings").unwrap();
        assert_eq!(p1, Some(BarScope::Command(CommandScope::Settings)));
        assert_eq!(i1, "");
        assert_eq!(k1, "settings");
        let (p2, i2, k2) = pop_scope(p1.as_ref(), "", &k1).unwrap();
        assert_eq!(p2, None);
        assert_eq!(i2, "settings");
        assert_eq!(k2, "");

        // ShortcutEdit -> Shortcuts -> unscoped in 2 pops.
        let sk_sc = BarScope::Command(CommandScope::ShortcutEdit("sidebar.toggle"));
        let (s1, _, sk1) = pop_scope(Some(&sk_sc), "cmd+b", "keys").unwrap();
        assert_eq!(s1, Some(BarScope::Command(CommandScope::Shortcuts)));
        let (s2, si2, _) = pop_scope(s1.as_ref(), "", &sk1).unwrap();
        assert_eq!(s2, None);
        assert_eq!(si2, "keys");

        // ShortcutEdit refuses macOS-reserved chords and warns on conflicts.
        let reserved = shortcut_edit_followups(&km, "sidebar.toggle", "cmd+q");
        assert_eq!(reserved[0].target, FollowupTarget::Prompt);
        assert!(reserved[0].subtitle.contains("reserved by macOS"));

        let conflict = shortcut_edit_followups(&km, "sidebar.toggle", "cmd+t");
        assert!(matches!(conflict[0].target, FollowupTarget::SetShortcut { replace: true, .. }));
        assert!(conflict[0].danger);

        // ResetSettings guardrail never puts ConfirmResetSettings at row 0 for "no" / "cancel".
        for safe in ["no", "cancel", "stop", "nope"] {
            let r = reset_settings_followups(safe);
            assert_eq!(r[0].target, FollowupTarget::Cancel);
            assert!(r.iter().any(|x| x.target == FollowupTarget::Cancel));
        }
    }

    /// "Sleep tabs after…" in the bar: the same six choices as Settings, the current one marked,
    /// a value from the file listed truthfully, and typed minutes taken as they are.
    #[test]
    fn sleep_after_scope_offers_the_choices_and_takes_typed_minutes() {
        let key = "tabs.sleep_after";
        let set = |minutes: u32| FollowupTarget::SetConfig { key, raw: minutes.to_string() };
        let mut cfg = Config::default();

        // Listed in the Settings scope with its value, and it opens the choices.
        let listed = settings_followups(&cfg, "sleep tabs");
        assert_eq!(listed[0].title, "Sleep tabs after");
        assert_eq!(listed[0].subtitle, "tabs.sleep_after · 2 h");
        assert_eq!(listed[0].target, FollowupTarget::EnterScope(CommandScope::SettingEdit(key)));

        let rows = setting_edit_followups(&cfg, key, "");
        assert_eq!(rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Never", "30 min", "1 h", "2 h", "4 h", "12 h"]);
        assert_eq!(rows.iter().map(|r| r.target.clone()).collect::<Vec<_>>(), [0, 30, 60, 120, 240, 720].map(set));
        assert_eq!(rows.iter().filter(|r| r.badge == Some("Current")).map(|r| r.title.as_str()).collect::<Vec<_>>(), ["2 h"]);

        // A custom value from the file sits in order among the choices, marked current, and the
        // default can be had back.
        cfg.tabs.sleep_after = 45;
        let rows = setting_edit_followups(&cfg, key, "");
        assert_eq!(rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Never", "30 min", "45 min", "1 h", "2 h", "4 h", "12 h", "Reset Sleep tabs after to default"]);
        assert_eq!(rows[2].badge, Some("Current"));
        assert_eq!(rows[7].target, set(120));

        // Typed minutes: a choice by its number, any other whole number as its own row.
        assert_eq!(setting_edit_followups(&cfg, key, "never").iter().map(|r| r.target.clone()).collect::<Vec<_>>(), [set(0)]);
        assert_eq!(setting_edit_followups(&cfg, key, "240").iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["4 h"]);
        let typed = setting_edit_followups(&cfg, key, "3 h");
        assert_eq!((typed[0].title.as_str(), typed[0].target.clone()), ("3 h", set(180)));
        // Words narrow the choices; nonsense says what is expected and sets nothing.
        let narrowed = setting_edit_followups(&cfg, key, "30 m");
        assert_eq!(narrowed[0].title, "30 min");
        assert!(narrowed.iter().all(|r| r.title != "Never" && r.title != "12 h"), "{:?}", narrowed.iter().map(|r| &r.title).collect::<Vec<_>>());
        let bad = setting_edit_followups(&cfg, key, "soonish");
        assert_eq!(bad.len(), 1);
        assert_eq!(bad[0].target, FollowupTarget::Prompt);
    }

    /// A demo browser with every row source a follow-up scope reads: pinned, kept (open and
    /// closed), kept and regular folders, a background tab elsewhere, an empty space and an archive.
    fn snapshot_browser() -> Browser {
        let mut b = sample_browser();
        let sp = b.active_space;
        let pinned = b.new_tab(sp, "https://news.ycombinator.com").unwrap();
        b.tab_mut(pinned).unwrap().title = "Hacker News".into();
        b.pin(pinned).unwrap();
        let kept = b.new_tab(sp, "https://kept.example/a").unwrap();
        b.tab_mut(kept).unwrap().title = "Kept A".into();
        b.keep_tab(kept).unwrap();
        let closed = b.new_tab(sp, "https://kept.example/b").unwrap();
        b.tab_mut(closed).unwrap().title = "Kept B".into();
        b.keep_tab(closed).unwrap();
        let in_kept_folder = b.new_tab(sp, "https://kept.example/c").unwrap();
        b.create_folder(sp, "Reading", Section::Kept, &[in_kept_folder]).unwrap();
        let in_reg_folder = b.new_tab(sp, "https://reg.example/d").unwrap();
        b.tab_mut(in_reg_folder).unwrap().title = "Reg D".into();
        b.create_folder(sp, "Inbox", Section::Regular, &[in_reg_folder]).unwrap();
        let docs = b.current().tabs.iter().copied().find(|t| b.tab(*t).is_some_and(|t| t.url.contains("docs.rs"))).unwrap();
        b.select_tab(docs).unwrap();
        let _ = b.close_page(closed);
        let work = b.spaces[1].id;
        let w = b.new_tab(work, "https://work.example").unwrap();
        b.tab_mut(w).unwrap().title = "Work page".into();
        b.new_space_background("Empty");
        let old = b.new_space_background("Old");
        let o = b.new_tab(old, "https://old.example").unwrap();
        b.tab_mut(o).unwrap().title = "Old page".into();
        b.archive_space(old, 7).unwrap();
        b.switch_space(sp).unwrap();
        b.select_tab(docs).unwrap();
        b
    }

    /// Every follow-up row as one line: kind, title, subtitle, action, target, badge, group, danger.
    fn render_rows(out: &mut String, call: &str, rows: &[FollowupItem]) {
        use std::fmt::Write;
        let _ = writeln!(out, "## {call}");
        for r in rows {
            let _ = writeln!(
                out,
                "{:?} | {} | {} | {} | {:?} | {:?} | {:?} | {}",
                r.kind, r.title, r.subtitle, r.action_label, r.target, r.badge, r.group, r.danger
            );
        }
    }

    /// Renders every follow-up scope's rows for fixed demo inputs and several queries.
    fn render_all_followups() -> String {
        use std::fmt::Write;
        let mut out = String::new();
        let o = &mut out;
        let b = snapshot_browser();
        let solo = Browser::new("Solo");
        let mut private = sample_browser();
        let (psid, _) = private.open_private("Private");
        let pt = private.new_tab(psid, "https://private.example").unwrap();
        private.tab_mut(pt).unwrap().title = "Private page".into();
        let mut lone = Browser::new("Lone");
        let lone_sp = lone.active_space;
        lone.new_tab(lone_sp, "https://lone.example").unwrap();
        let browsers: [(&str, &Browser); 4] = [("demo", &b), ("solo", &solo), ("private", &private), ("lone", &lone)];
        let long = "x".repeat(70);
        let names = ["", "  ", "Work", "personal", "Fresh", "Reading", long.as_str()];
        let filters = ["", "docs", "work", "kept", "up", "in", "zzz"];
        let engines = [("DuckDuckGo", "https://duckduckgo.com/?q={}"), ("Google", "https://www.google.com/search?q={}"), ("Custom", "https://search.example/?q={}")];

        for (ename, etpl) in engines {
            for filter in ["", "go", "gh", "ddg", "wi", "kagi pricing", "wiki rust async", "rust", "private browsing tips", "s"] {
                for carried in ["", "carried"] {
                    for (in_private, has_tab) in [(false, true), (true, true), (false, false)] {
                        let rows = search_picker_followups(filter, carried, ename, etpl, in_private, has_tab);
                        render_rows(o, &format!("search_picker {ename} {filter:?} {carried:?} private={in_private} tab={has_tab}"), &rows);
                    }
                }
            }
            for target in [SearchTarget::Split, SearchTarget::Private, SearchTarget::Site("Kagi"), SearchTarget::Site("Nope")] {
                for q in ["", " rust async "] {
                    render_rows(o, &format!("search_query {ename} {target:?} {q:?}"), &search_query_followups(target, q, ename, etpl));
                    render_rows(o, &format!("pick_search_step {ename} {target:?} {q:?}"), &[]);
                    let _ = writeln!(o, "{:?}", pick_search_step(target, q, ename, etpl));
                }
            }
            for q in ["", "github.com", "rust async", "localhost:8080"] {
                render_rows(o, &format!("new_tab_in_split {ename} {q:?}"), &new_tab_in_split_followups(q, ename, etpl));
            }
        }

        for (bn, br) in browsers {
            let normal: Vec<SpaceId> = br.spaces.iter().map(|s| s.id).chain([SpaceId(999)]).collect();
            for name in names {
                render_rows(o, &format!("new_space {bn} {name:?}"), &new_space_followups(br, name));
                for target in std::iter::once(None).chain(normal.iter().copied().map(Some)) {
                    render_rows(o, &format!("rename_space {bn} {target:?} {name:?}"), &rename_space_followups(br, target, name));
                }
                for kept in [true, false] {
                    render_rows(o, &format!("new_folder {bn} kept={kept} {name:?}"), &new_folder_followups(br, kept, name));
                }
            }
            for q in ["", "delete", "end", "no", "Personal", "solo"] {
                render_rows(o, &format!("delete_space {bn} {q:?}"), &delete_space_followups(br, q));
                for target in std::iter::once(None).chain(normal.iter().copied().map(Some)) {
                    render_rows(o, &format!("archive_space {bn} {target:?} {q:?}"), &archive_space_followups(br, target, q));
                }
            }
            for q in filters {
                render_rows(o, &format!("split_with {bn} {q:?}"), &split_with_followups(br, q));
                render_rows(o, &format!("move_tab {bn} {q:?}"), &move_tab_followups(br, q));
                render_rows(o, &format!("spaces {bn} {q:?}"), &space_followups(br, q));
                for &sid in &normal {
                    render_rows(o, &format!("space_scope {bn} {sid:?} {q:?}"), &space_scope_followups(br, sid, q));
                }
            }
            for q in ["", "old", "zzz"] {
                render_rows(o, &format!("archived_spaces {bn} {q:?}"), &archived_spaces_followups(br, q));
            }
            let archives: Vec<ArchiveId> = br.archived.iter().map(|a| a.id).chain([ArchiveId(999)]).collect();
            for id in archives {
                for q in ["", "delete", "Old", "no"] {
                    render_rows(o, &format!("delete_archived_space {bn} {id:?} {q:?}"), &delete_archived_space_followups(br, id, q));
                }
            }
        }
        for q in ["", "in", "100", "smaller", "zzz"] {
            render_rows(o, &format!("zoom {q:?}"), &zoom_followups(q));
        }
        for q in ["", "reset", "Reset", "no"] {
            render_rows(o, &format!("reset_settings {q:?}"), &reset_settings_followups(q));
        }

        // Settings: the defaults, and every setting moved off its default where one can be.
        let def = Config::default();
        let mut changed = Config::default();
        for spec in settings::SETTINGS {
            let raw = match spec.kind {
                SettingKind::Bool => (settings::value_of(&def, spec) != TomlValue::Bool(true)).to_string(),
                SettingKind::Enum(choices) => choices.last().map(|(c, _)| c.to_string()).unwrap_or_default(),
                SettingKind::Minutes(_) => "45".into(),
                SettingKind::Suggest => "off".into(),
                SettingKind::StringList { .. } => "[\"one\",\"two\",\"three\"]".into(),
                SettingKind::SearchUrl => "https://kagi.com/search?q={}".into(),
                SettingKind::EndpointUrl => "https://api.example/v1".into(),
                SettingKind::DownloadsFolder => continue,
                SettingKind::Text { .. } | SettingKind::NonEmptyText { .. } => "Custom".into(),
            };
            if let Ok(val) = settings::parse_value(spec, &raw) {
                let _ = settings::apply_to_config(&mut changed, spec, &val);
            }
        }
        for (cn, cfg) in [("default", &def), ("changed", &changed)] {
            for q in ["", "sleep", "dark", "search", "zzzz"] {
                render_rows(o, &format!("settings {cn} {q:?}"), &settings_followups(cfg, q));
            }
            for spec in settings::SETTINGS {
                if matches!(spec.kind, SettingKind::DownloadsFolder) {
                    continue;
                }
                for q in ["", "on", "off", "auto", "90", "3 h", "30 m", "never", "soonish", "Kagi", "duck", "https://x.example/?q={}", "two", "bad value"] {
                    render_rows(o, &format!("setting_edit {cn} {} {q:?}", spec.key), &setting_edit_followups(cfg, spec.key, q));
                }
            }
        }
        render_rows(o, "setting_edit missing", &setting_edit_followups(&def, "no.such.key", ""));

        let km = Keymap::default();
        for q in ["", "reload", "sidebar", "zzzz"] {
            render_rows(o, &format!("shortcuts {q:?}"), &shortcuts_followups(&km, q));
        }
        for (id, _) in settings::all_shortcut_commands().into_iter().take(6) {
            for q in ["", "cmd+b", "cmd+q", "cmd+t", "cmd+shift+y, f5", "bogus+", ",", "un", "unbind", "re", "reset", "clear"] {
                render_rows(o, &format!("shortcut_edit {id} {q:?}"), &shortcut_edit_followups(&km, id, q));
            }
        }
        out
    }

    /// Every follow-up scope's rows for fixed inputs stay exactly as recorded in
    /// `scope/followups.snap` (set `LOINTAIN_UPDATE_SNAPSHOT=1` to record them again).
    #[test]
    fn followup_rows_match_the_snapshot() {
        let got = render_all_followups();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/scope/followups.snap");
        if std::env::var_os("LOINTAIN_UPDATE_SNAPSHOT").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &got).unwrap();
        }
        let want = std::fs::read_to_string(&path).expect("snapshot recorded");
        if got != want {
            let line = got.lines().zip(want.lines()).position(|(a, b)| a != b).unwrap_or(got.lines().count().min(want.lines().count()));
            panic!(
                "follow-up rows changed at line {}:\n got: {:?}\nwant: {:?}",
                line + 1,
                got.lines().nth(line),
                want.lines().nth(line)
            );
        }
    }

    proptest! {
        #[test]
        fn scope_state_machine_properties(
            query in "[a-z0-9 ]{0,24}",
            filter in "[a-z0-9 ]{0,60}",
            has_completion in any::<bool>(),
            in_private in any::<bool>(),
            has_active_tab in any::<bool>(),
            engine_idx in 0usize..4,
        ) {
            let (ename, etpl) = match engine_idx {
                0 => ("DuckDuckGo", "https://duckduckgo.com/?q={}"),
                1 => ("Google", "https://www.google.com/search?q={}"),
                2 => ("Kagi", "https://kagi.com/search?q={}"),
                _ => ("Custom", "https://search.example/?q={}"),
            };
            let b = sample_browser();
            let src = Sources { browser: &b, history: &[], mods: &[], search_template: etpl, search_name: ename, preview_pdfs: true };
            let items = rank(&query, &src);
            let row0 = items.first();
            let entered = enter_scope(None, row0, &query, 0, has_completion);
            let empty = query.trim().is_empty();

            if has_completion {
                prop_assert!(entered.is_none());
            } else if empty {
                prop_assert_eq!(entered.as_ref().map(|(s, _)| s), Some(&BarScope::SearchPicker));
            } else if row0.is_some_and(|r| command_scope_for_item(r).is_some()) {
                prop_assert!(matches!(entered, Some((BarScope::Command(_), _))));
            } else {
                prop_assert!(entered.is_none());
            }

            if let Some((scope, saved)) = entered {
                prop_assert_eq!(enter_scope(Some(&scope), row0, "follow", 0, false), None);

                match &scope {
                    BarScope::SearchPicker => {
                        let fups = search_picker_followups("", "", ename, etpl, in_private, has_active_tab);
                        prop_assert!(!fups.is_empty());
                        prop_assert!(fups.iter().all(|r| r.title != ename));
                        if in_private {
                            prop_assert!(fups.iter().all(|r| r.target != FollowupTarget::PickSearch(SearchTarget::Private)));
                        }
                        if !has_active_tab {
                            prop_assert!(fups.iter().all(|r| r.target != FollowupTarget::PickSearch(SearchTarget::Split)));
                        }
                        if let FollowupTarget::PickSearch(target) = fups[0].target {
                            let step = pick_search_step(target, "", ename, etpl);
                            prop_assert_eq!(step, PickSearchOutcome::EnterQuery(BarScope::SearchQuery { target }));
                            let sq = BarScope::SearchQuery { target };
                            let (p1, i1, k1) = pop_scope(Some(&sq), "hello world", "").unwrap();
                            prop_assert_eq!(p1.as_ref(), Some(&BarScope::SearchPicker));
                            prop_assert_eq!(i1, "");
                            prop_assert_eq!(k1.as_str(), "hello world");
                            prop_assert_eq!(restore_picker_sel(&fups, Some(target)), 0);
                            prop_assert!(matches!(pick_search_step(target, &k1, ename, etpl), PickSearchOutcome::Execute(_)));
                            let (p2, i2, k2) = pop_scope(p1.as_ref(), "", &k1).unwrap();
                            prop_assert_eq!(p2, None);
                            prop_assert_eq!(i2, "hello world");
                            prop_assert_eq!(k2, "");
                        }
                    }
                    BarScope::Command(_) => {
                        prop_assert_eq!(&saved, &query);
                        let (next, restored, kept) = pop_scope(Some(&scope), "", &saved).unwrap();
                        prop_assert_eq!(next, None);
                        prop_assert_eq!(restored, query);
                        prop_assert_eq!(kept, "");
                    }
                    BarScope::SearchQuery { .. } | BarScope::Space(_) => prop_assert!(false),
                }
            }

            // DeleteSpace invariant over ANY filter string.
            let del_rows = delete_space_followups(&b, &filter);
            prop_assert!(del_rows.iter().any(|r| r.target == FollowupTarget::Cancel));
            let ft = filter.trim();
            if !ft.is_empty() && !ft.eq_ignore_ascii_case("delete") && !ft.eq_ignore_ascii_case("Personal") {
                prop_assert_eq!(del_rows[0].target.clone(), FollowupTarget::Cancel);
            }

            // NewSpace name cap.
            let ns_rows = new_space_followups(&b, &filter);
            if let FollowupTarget::CreateSpace(name) = &ns_rows[0].target {
                prop_assert!(name.chars().count() <= MAX_SPACE_NAME);
            }

            // SearchPicker filtering never drops non-target words.
            if !ft.is_empty() {
                let pf = search_picker_followups(ft, "", ename, etpl, in_private, has_active_tab);
                prop_assert!(!pf.is_empty());
                if !matches!(pf[0].target, FollowupTarget::PickSearch(_)) {
                    let has_search_url = matches!(&pf[0].target, FollowupTarget::Search(u) | FollowupTarget::SearchSplit(u) | FollowupTarget::SearchPrivate(u) if !u.is_empty());
                    prop_assert!(has_search_url);
                }
            }
        }
    }
}
