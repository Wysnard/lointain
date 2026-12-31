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
use crate::model::{Browser, FolderId, Section, SpaceColor, SpaceId, TabId, TabKind};
use crate::settings::{self, SettingKind};
use crate::shelf::ShelfId;
use crate::url::{self, Typed};

/// Maximum length (in Unicode scalar values) of a space name entered from the bar or inline editor.
pub use crate::model::MAX_SPACE_NAME;

// ---- Scope & follow-up types --------------------------------------------------------------------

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
    /// Search in this folder: only its tabs, then what can be done to the whole folder.
    Folder(FolderId),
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
    /// Review ending a private session.
    EndPrivate,
    /// The shelf: let-go folders and Spaces and closed tabs, newest first (Restore via Enter, ⌘⌫ or
    /// the trash button to delete one).
    Shelf,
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
    /// Pick the active tab's folder's colour: its space's, a palette colour, or `#hex`.
    FolderColour,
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
    /// Confirm ending a private session.
    ConfirmEndPrivate,
    /// Ask to let this Space go in the confirmation dialog.
    ArchiveSpace(SpaceId),
    /// Bring this back from the shelf.
    Restore(ShelfId),
    /// Give a folder a colour of its own, or its space's (`None`).
    SetFolderColour { folder: FolderId, color: Option<SpaceColor> },
    /// Run a whole-folder command on this folder (not the active tab's).
    FolderAction { folder: FolderId, action: Action },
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
    /// What it is set to now, for a setting. Unlike the badge, it stays when the row is selected.
    pub value: Option<String>,
    /// Optional section header shown when a new group begins in the unfiltered follow-up list.
    pub group: Option<&'static str>,
    pub danger: bool,
}

impl FollowupItem {
    /// A plain row: no badge, no group header, not dangerous.
    pub fn new(kind: Kind, title: impl Into<String>, subtitle: impl Into<String>, action_label: &'static str, target: FollowupTarget) -> Self {
        FollowupItem { kind, title: title.into(), subtitle: subtitle.into(), action_label, target, badge: None, value: None, group: None, danger: false }
    }

    /// The same row, saying what it is set to now.
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// A plain `Kind::Command` row.
    pub fn command(title: impl Into<String>, subtitle: impl Into<String>, action_label: &'static str, target: FollowupTarget) -> Self {
        Self::new(Kind::Command, title, subtitle, action_label, target)
    }

    /// The same row with this badge (`None` leaves it without one).
    pub fn badge(mut self, badge: impl Into<Option<&'static str>>) -> Self {
        self.badge = badge.into();
        self
    }

    /// The same row under this section header.
    pub fn group(mut self, group: &'static str) -> Self {
        self.group = Some(group);
        self
    }

    /// The same row, marked dangerous.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

// ---- Follow-up row builders ---------------------------------------------------------------------

/// A `Back` row that only pops the scope (`FollowupTarget::Cancel`): refusals and `Cancel` rows.
pub(crate) fn back_row(title: impl Into<String>, subtitle: impl Into<String>) -> FollowupItem {
    FollowupItem::command(title, subtitle, "Back", FollowupTarget::Cancel)
}

/// The row shown when the scoped Space is gone (or private), leading back to the command bar.
fn space_unavailable_row() -> FollowupItem {
    back_row("Space is no longer available", "Return to the command bar")
}

/// An informational row with no action label: Enter stays in the scope (`FollowupTarget::Prompt`).
fn prompt_row(kind: Kind, title: impl Into<String>, subtitle: impl Into<String>) -> FollowupItem {
    FollowupItem::new(kind, title, subtitle, "", FollowupTarget::Prompt)
}

/// A `Kind::Command` row that runs `action`, titled with the action's own title.
fn action_row(action: Action, subtitle: impl Into<String>, action_label: &'static str) -> FollowupItem {
    FollowupItem::command(action.title(), subtitle, action_label, FollowupTarget::Action(action))
}

/// One choice among a setting's values: `Current` (and badged so) when `active`, else `Apply`.
fn choice_row(title: impl Into<String>, subtitle: impl Into<String>, target: FollowupTarget, active: bool) -> FollowupItem {
    FollowupItem::command(title, subtitle, if active { "Current" } else { "Apply" }, target).badge(active.then_some("Current"))
}

/// A confirmation pair: the `action` row leads only when the typed text `confirmed` it, so any
/// other text puts `cancel` on row 0 and Enter safely cancels.
fn confirm_rows(confirmed: bool, action: FollowupItem, cancel: FollowupItem) -> Vec<FollowupItem> {
    if confirmed { vec![action, cancel] } else { vec![cancel, action] }
}

// ---- Visual mode & entering and leaving scopes --------------------------------------------------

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
            BarScope::Command(CommandScope::EndPrivate | CommandScope::ResetSettings) => VisualMode::Danger,
            BarScope::Command(_) => VisualMode::Command,
            BarScope::Space(_) | BarScope::Folder(_) => VisualMode::Neutral,
        };
    }
    if query.trim().is_empty() && sel == 0 {
        return VisualMode::Neutral;
    }
    match selected.map(|i| (&i.kind, &i.target)) {
        Some((Kind::Search, _)) if !query.trim().is_empty() => VisualMode::Query,
        Some((Kind::Command, Target::Action(Action::DeleteSpace | Action::EndPrivate | Action::SignOutSpace))) => VisualMode::Danger,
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
            Action::EndPrivate => Some(CommandScope::EndPrivate),
            Action::Shelf => Some(CommandScope::Shelf),
            Action::FolderColour => Some(CommandScope::FolderColour),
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
        BarScope::Command(_) | BarScope::Space(_) | BarScope::Folder(_) => Some((None, saved_query.to_string(), String::new())),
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

// ---- Search targets & bar labels ----------------------------------------------------------------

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
pub fn chip_label(scope: &BarScope, saved_query: &str, _in_private: bool) -> String {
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
            CommandScope::NewSpace => "New Space".into(),
            CommandScope::RenameSpace { .. } => "Rename Space".into(),
            CommandScope::NewKeptFolder => "New kept folder".into(),
            CommandScope::NewRegularFolder => "New regular folder".into(),
            CommandScope::Appearance => "Colour & transparency".into(),
            CommandScope::SplitWith => "Split with".into(),
            CommandScope::NewTabInSplit => "New tab in split".into(),
            CommandScope::MoveTab => "Move tab".into(),
            CommandScope::EndPrivate => "End private browsing".into(),
            CommandScope::Shelf => "Shelf".into(),
            CommandScope::Zoom => "Zoom".into(),
            CommandScope::Spaces => "Switch Space".into(),
            CommandScope::Extensions => "Extensions".into(),
            CommandScope::Settings => "Settings".into(),
            CommandScope::SettingEdit(key) => settings::find(key).map(|s| s.title).unwrap_or(key).into(),
            CommandScope::Shortcuts => "Shortcuts".into(),
            CommandScope::ShortcutEdit(id) => settings::shortcut_title(id).into(),
            CommandScope::ResetSettings => "Reset settings".into(),
            CommandScope::FolderColour => "Folder colour".into(),
        },
        BarScope::Space(_) => "Space".into(),
        BarScope::Folder(_) => "Folder".into(),
    }
}

/// Accessible name for the bar text field given the active scope.
pub fn field_label(scope: Option<&BarScope>, _in_private: bool) -> String {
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
            CommandScope::NewSpace => "New Space name".into(),
            CommandScope::RenameSpace { .. } => "Rename Space".into(),
            CommandScope::NewKeptFolder => "New kept folder name".into(),
            CommandScope::NewRegularFolder => "New regular folder name".into(),
            CommandScope::Appearance => "Filter colour or transparency".into(),
            CommandScope::SplitWith => "Filter tabs to open beside".into(),
            CommandScope::NewTabInSplit => "Address or search to open beside".into(),
            CommandScope::MoveTab => "Filter Space or tab move".into(),
            CommandScope::EndPrivate => "Confirm ending private browsing".into(),
            CommandScope::Shelf => "Find on the shelf".into(),
            CommandScope::Zoom => "Filter zoom options".into(),
            CommandScope::Spaces => "Filter Spaces".into(),
            CommandScope::Extensions => "Filter extensions".into(),
            CommandScope::Settings => "Filter settings".into(),
            CommandScope::SettingEdit(key) => format!("Edit {}", settings::find(key).map(|s| s.title).unwrap_or(key)),
            CommandScope::Shortcuts => "Filter keyboard shortcuts".into(),
            CommandScope::ShortcutEdit(id) => format!("Edit shortcut for {}", settings::shortcut_title(id)),
            CommandScope::ResetSettings => "Confirm resetting all settings to defaults".into(),
            CommandScope::FolderColour => "Filter folder colours".into(),
        },
        BarScope::Space(_) => "Find a page or action".into(),
        BarScope::Folder(_) => "Find a tab in this folder".into(),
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
            CommandScope::NewSpace => "Name this Space…",
            CommandScope::RenameSpace { .. } => "Type a new Space name…",
            CommandScope::NewKeptFolder => "Name this kept folder…",
            CommandScope::NewRegularFolder => "Name this regular folder…",
            CommandScope::Appearance => "Colour, #hex, or transparency…",
            CommandScope::SplitWith => "Pick a tab to open beside…",
            CommandScope::NewTabInSplit => "Address or search to open beside…",
            CommandScope::MoveTab => "Choose a Space or tab action…",
            CommandScope::EndPrivate => "Press Enter to confirm, or Esc to cancel",
            CommandScope::Shelf => "Name, tab title or address…",
            CommandScope::Zoom => "Zoom in, out, or actual size…",
            CommandScope::Spaces => "Filter Spaces…",
            CommandScope::Extensions => "Pick an extension or manage…",
            CommandScope::Settings => "Filter settings…",
            CommandScope::SettingEdit(key) => match settings::find(key).map(|s| s.kind) {
                Some(SettingKind::Enum(_)) => "Choose an option…",
                Some(SettingKind::StringList { .. }) => "Type a new item to add, or pick one to remove…",
                Some(SettingKind::SearchUrl) => "Pick a preset or type a URL with {}…",
                Some(SettingKind::Suggest) => "Type auto, off, or a suggest URL with {}…",
                Some(SettingKind::DownloadsFolder) => "Type a folder path, e.g. ~/Downloads…",
                Some(SettingKind::EndpointUrl) => "Type http://… or leave empty to clear…",
                Some(SettingKind::Minutes(_)) => "Choose, or type minutes (90, 3 h, never)…",
                Some(SettingKind::Count(_)) => "Choose, or type a tab limit (5, 8, no limit)…",
                Some(SettingKind::Days(_, "Forever")) => "Choose, or type a time (45 days, 3 months, forever)…",
                Some(SettingKind::Days(..)) => "Choose, or type days (30, 2 weeks, never)…",
                _ => "Type a new value…",
            },
            CommandScope::Shortcuts => "Filter commands or keys…",
            CommandScope::ShortcutEdit(_) => "Type a chord (e.g. cmd+b), or choose unbind / reset…",
            CommandScope::ResetSettings => "Press Enter to reset, or Esc to cancel",
            CommandScope::FolderColour => "Colour or #hex…",
        },
        BarScope::Space(_) => "Find a page or action",
        BarScope::Folder(_) => "Find a tab in this folder…",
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
            CommandScope::Appearance | CommandScope::FolderColour => "pick",
            CommandScope::EndPrivate => "review",
            CommandScope::Shelf => "open",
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

// ---- Search picker follow-ups -------------------------------------------------------------------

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
        let action = if has_carried { "Search" } else { "Select" };
        rows.push(FollowupItem::new(Kind::Search, name, host, action, FollowupTarget::PickSearch(SearchTarget::Site(name))).group("SEARCH ON"));
    }

    // 2. Special search modes with the default engine (split and private).
    if has_active_tab {
        let action = if has_carried { "Open beside" } else { "Select" };
        let subtitle = format!("Open {default_name} results beside this tab");
        rows.push(FollowupItem::new(Kind::Search, "Search in a split", subtitle, action, FollowupTarget::PickSearch(SearchTarget::Split)).group("OPEN AS"));
    }
    if !in_private {
        let action = if has_carried { "Private" } else { "Select" };
        let subtitle = format!("Open {default_name} results in a private tab");
        rows.push(FollowupItem::new(Kind::Search, "Search privately", subtitle, action, FollowupTarget::PickSearch(SearchTarget::Private)).group("OPEN AS"));
    }

    let q = filter.trim();
    if q.is_empty() {
        return rows;
    }
    let direct = || {
        let target = FollowupTarget::Search(url::search_url(default_template, q));
        FollowupItem::new(Kind::Search, format!("Search {default_name} for “{q}”"), "Search directly", "Search", target)
    };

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
        matched.push(direct());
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
    let mut out = vec![direct()];
    if !in_private {
        let target = FollowupTarget::SearchPrivate(url::search_url(default_template, q));
        out.push(FollowupItem::new(Kind::Search, format!("Search {default_name} privately for “{q}”"), "Open in a private tab", "Private", target));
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
    vec![FollowupItem::new(Kind::Search, title, host, action_label, ft)]
}

// ---- Tab, space & folder follow-ups -------------------------------------------------------------

/// Builds follow-up rows for `CommandScope::NewTabInSplit` (type an address or search to open beside).
/// Returns empty when `query` is blank so Enter never targets a dead prompt row.
pub fn new_tab_in_split_followups(query: &str, default_name: &str, default_template: &str) -> Vec<FollowupItem> {
    let q = query.trim();
    if q.is_empty() {
        return vec![];
    }
    let row = match url::interpret(q) {
        Some(Typed::Url(u)) => {
            let title = format!("Open {} in a split", url::display(&u));
            FollowupItem::new(Kind::Open, title, "Open beside this tab", "Open beside", FollowupTarget::SearchSplit(u))
        }
        _ => {
            let target = FollowupTarget::SearchSplit(url::search_url(default_template, q));
            FollowupItem::new(Kind::Search, format!("Search {default_name} in a split for “{q}”"), "Open beside this tab", "Open beside", target)
        }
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
        format!("A Space named “{name}” already exists")
    } else {
        "New Space, with its own logins".into()
    };
    vec![FollowupItem::new(Kind::Space, format!("Create Space “{name}”"), subtitle, "Create", FollowupTarget::CreateSpace(name))]
}

/// Builds the follow-up row for `CommandScope::RenameSpace`, aligning validation with Space
/// creation (trimming whitespace, rejecting empty names, capping to [`MAX_SPACE_NAME`] chars,
/// refusing private or missing spaces, and noting duplicate names honestly).
pub fn rename_space_followups(browser: &Browser, target: Option<SpaceId>, filter: &str) -> Vec<FollowupItem> {
    if browser.in_private() {
        return vec![back_row("Leave private browsing to rename a Space", "Return to the command bar").badge("Protected")];
    }
    let sid = target.unwrap_or(browser.active_space);
    let Some(sp) = browser.space(sid).filter(|s| !s.private) else {
        return vec![space_unavailable_row()];
    };
    let empty_name = || vec![prompt_row(Kind::Space, format!("Type a new name for “{}”", sp.name), "Space name cannot be empty · Esc to cancel")];
    let raw = filter.trim();
    if raw.is_empty() {
        return empty_name();
    }
    let trimmed = raw.chars().count() > MAX_SPACE_NAME;
    let capped: String = raw.chars().take(MAX_SPACE_NAME).collect();
    let name = capped.trim().to_string();
    if name.is_empty() {
        return empty_name();
    }
    if name == sp.name {
        return vec![prompt_row(Kind::Space, format!("Already named “{name}”"), "Type a different name, or Esc to cancel")];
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
        format!("Another Space is already named “{name}”")
    } else {
        format!("Keeps tabs, folders, colour, and position")
    };
    let title = format!("Rename “{}” to “{name}”", sp.name);
    vec![FollowupItem::new(Kind::Space, title, subtitle, "Rename", FollowupTarget::RenameSpace { space: sid, name })]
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
        return vec![prompt_row(Kind::Command, format!("“{name}” already exists in {}", sp.name), "Choose a different folder name")];
    }
    let kind_word = if kept { "kept" } else { "regular" };
    let subtitle = if trimmed {
        format!("Trimmed to {max} characters · New {kind_word} folder in {}", sp.name)
    } else if kept {
        format!("New kept folder in {}", sp.name)
    } else {
        format!("New regular folder in {}", sp.name)
    };
    vec![FollowupItem::command(format!("Create {kind_word} folder “{name}”"), subtitle, "Create", FollowupTarget::CreateFolder { name, kept })]
}

/// Ending a private session never targets a normal Space.
pub fn end_private_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    let Some(sp) = browser.private_space().and_then(|id| browser.space(id)) else {
        return vec![back_row("No private browsing to end", "Return to the command bar")];
    };
    let n = sp.ordered().count();
    let subtitle = format!("Closes {n} private tab{} and clears cookies", if n == 1 { "" } else { "s" });
    let end = FollowupItem::command("End private browsing", subtitle, "End", FollowupTarget::ConfirmEndPrivate).danger();
    let q = filter.trim();
    let confirmed = q.is_empty() || q.eq_ignore_ascii_case("end") || q.eq_ignore_ascii_case(&sp.name);
    confirm_rows(confirmed, end, back_row("Cancel", "Keep private browsing open"))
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
        .map(|t| FollowupItem::new(Kind::Tab, t.label(), url::display(&t.url), "Open beside", FollowupTarget::SplitWithTab(t.id)))
        .collect();
    if rows.is_empty() {
        let subtitle = "No other tabs in this Space. Open a new page beside this one.";
        rows.push(FollowupItem::command("New tab in split", subtitle, "Open", FollowupTarget::Action(Action::NewTabInSplit)));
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
                let target = FollowupTarget::Mod(format!("move-tab:{}", sp.id.0));
                rows.push(FollowupItem::new(Kind::Space, sp.name.clone(), "", "Move here", target).group("MOVE TO SPACE"));
            }
        }
        for (action, subtitle, action_label) in [
            (Action::MoveTabUp, "One slot up", "Move"),
            (Action::MoveTabDown, "One slot down", "Move"),
            (Action::PinTab, "Pin to top of sidebar", "Toggle"),
        ] {
            rows.push(action_row(action, subtitle, action_label).group("THIS SPACE"));
        }
    }
    filter_followups(rows, filter)
}

/// Builds follow-up rows for `CommandScope::Zoom`.
pub fn zoom_followups(filter: &str) -> Vec<FollowupItem> {
    let rows = vec![
        action_row(Action::ZoomIn, "Make page larger", "Apply").badge("+"),
        action_row(Action::ZoomOut, "Make page smaller", "Apply").badge("−"),
        action_row(Action::ZoomReset, "Reset page zoom to 100%", "Apply").badge("100%"),
    ];
    filter_followups(rows, filter)
}

/// Builds a truthful open-vs-kept summary subtitle for a Space, matching `space_scope_followups`.
fn space_counts_subtitle(browser: &Browser, sp: &crate::model::Space) -> String {
    let open = sp
        .folders_in(Section::Regular)
        .flat_map(|f| f.tabs.iter())
        .chain(sp.tabs.iter())
        .filter_map(|id| browser.tab(*id))
        .filter(|t| t.open)
        .count();
    let kept = sp
        .pinned
        .iter()
        .chain(sp.kept.iter())
        .chain(sp.folders_in(Section::Kept).flat_map(|f| f.tabs.iter()))
        .count();
    match (open, kept) {
        (0, 0) => "Empty Space".to_string(),
        (o, 0) => format!("{o} open tab{}", if o == 1 { "" } else { "s" }),
        (0, k) => format!("{k} kept link{}", if k == 1 { "" } else { "s" }),
        (o, k) => format!("{o} open · {k} kept"),
    }
}

/// Builds follow-up rows for `CommandScope::Spaces`.
pub fn space_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    let mut rows: Vec<FollowupItem> = browser
        .spaces
        .iter()
        .filter(|s| !s.private)
        .map(|s| {
            let here = s.id == browser.active_space;
            let subtitle = space_counts_subtitle(browser, s);
            FollowupItem::new(Kind::Space, s.name.clone(), subtitle, if here { "Current" } else { "Switch" }, FollowupTarget::Space(s.id))
        })
        .collect();
    rows.push(action_row(Action::NewSpace, "Create a new Space", "Create"));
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
    let Some(sp) = browser.space(target).filter(|s| !s.private) else {
        return vec![space_unavailable_row()];
    };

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

    // Rows offered in both branches below.
    let keep = active_tab.filter(|t| same_side && is_keepable_url(&t.url) && !browser.has_kept_url(target, &t.url)).map(|t| {
        let title = format!("Keep this page in {}", sp.name);
        FollowupItem::command(title, url::display(&t.url), "Keep", FollowupTarget::KeepCurrentInSpace(target)).group("ACTIONS")
    });
    let rename_row = || {
        let scope = CommandScope::RenameSpace { space: Some(target), from_space_scope: true };
        FollowupItem::command("Rename Space", format!("Rename {}", sp.name), "Rename", FollowupTarget::EnterScope(scope)).group("ACTIONS")
    };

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
        rows.push(FollowupItem::new(Kind::Space, format!("Switch to {}", sp.name), switch_sub, "Switch", FollowupTarget::Space(target)).group("ACTIONS"));
        rows.extend(keep);
        if same_side
            && active_kind == Some(TabKind::Regular)
            && let Some(t) = active_tab
        {
            let title = format!("Move this tab to {}", sp.name);
            rows.push(FollowupItem::command(title, t.label(), "Move tab", FollowupTarget::MoveActiveTabToSpace(target)).group("ACTIONS"));
        }
    } else {
        rows.extend(keep);
        rows.push(action_row(Action::Appearance, format!("Change {}’s colour or glass", sp.name), "Customize").group("ACTIONS"));
        rows.push(action_row(Action::NewKeptFolder, format!("Organize kept links in {}", sp.name), "Create").group("ACTIONS"));
    }
    if same_side {
        rows.push(rename_row());
    }
    if same_side && browser.can_archive_normal() {
        let subtitle = format!("{} leaves the sidebar for the shelf, to restore later", sp.name);
        rows.push(FollowupItem::command("Let go of this Space…", subtitle, "Review", FollowupTarget::ArchiveSpace(target)).group("ACTIONS"));
    }

    for t in open_regular {
        let disp = url::display(&t.url);
        let subtitle = match sp.folder_of(t.id) {
            Some(f) => format!("{} · {disp}", f.name),
            None => disp,
        };
        let badge = (same_space && sp.active == Some(t.id)).then_some("Active");
        rows.push(FollowupItem::new(Kind::Tab, t.label(), subtitle, "Switch to tab", FollowupTarget::SelectTab(t.id)).badge(badge).group("OPEN TABS"));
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
        let action = if t.open { "Switch to tab" } else { "Open" };
        rows.push(FollowupItem::new(Kind::Tab, t.label(), subtitle, action, FollowupTarget::SelectTab(t.id)).badge(badge).group("KEPT LINKS"));
    }

    filter_followups_limit(rows, filter, 32)
}

// ---- Folder follow-ups --------------------------------------------------------------------------

/// Rows for `BarScope::Folder(fid)`, "search in this folder": the folder's tabs (open ones to
/// switch to, closed kept links to open), then the whole-folder actions that apply to it.
pub fn folder_scope_followups(browser: &Browser, fid: FolderId, filter: &str) -> Vec<FollowupItem> {
    let sp = browser.current();
    let Some(f) = sp.folder(fid) else {
        return vec![back_row("Folder is no longer available", "Return to the command bar")];
    };
    let kept = f.section == Section::Kept;
    let mut rows: Vec<FollowupItem> = Vec::with_capacity(f.tabs.len() + 8);
    for t in f.tabs.iter().filter_map(|id| browser.tab(*id)) {
        let disp = url::display(if t.open { &t.url } else { t.original_url() });
        let badge = if sp.active == Some(t.id) {
            Some("Active")
        } else if !t.open {
            Some("Closed")
        } else {
            None
        };
        let action = if t.open { "Switch to tab" } else { "Open" };
        rows.push(FollowupItem::new(Kind::Tab, t.label(), disp, action, FollowupTarget::SelectTab(t.id)).badge(badge).group("IN THIS FOLDER"));
    }
    if f.tabs.is_empty() {
        rows.push(prompt_row(Kind::Command, format!("“{}” is empty", f.name), "Drag a tab here, or move one with its menu").group("IN THIS FOLDER"));
    }
    let open = f.tabs.iter().filter(|&&t| browser.tab(t).is_some_and(|x| x.open)).count();
    let n = f.tabs.len();
    // Every row acts on this folder, whichever tab is active.
    let act = |action: Action, sub: String, label: &'static str| FollowupItem::command(action.title(), sub, label, FollowupTarget::FolderAction { folder: fid, action }).group("FOLDER");
    if kept {
        let sub = if n == 1 { "Its link becomes a regular tab".to_string() } else { format!("{n} links become regular tabs") };
        rows.push(act(Action::ReleaseFolder, sub, "Stop keeping"));
    } else {
        let sub = if n == 1 { "Its tab becomes a kept link".to_string() } else { format!("{n} tabs become kept links") };
        rows.push(act(Action::KeepFolder, sub, "Keep"));
    }
    if open >= 2 {
        rows.push(act(Action::SplitInFolder, "Two of its pages side by side".into(), "Split"));
    }
    rows.push(act(Action::DuplicateFolder, format!("A copy of “{}”", f.name), "Duplicate"));
    rows.push(act(Action::FolderColour, "Its Space’s colour, a palette colour, or #hex".into(), "Pick"));
    if open > 0 {
        let sub = if kept { "Pages close, links stay" } else { "Pages close, the folder stays" };
        rows.push(act(Action::CloseFolderTabs, sub.into(), "Close"));
    }
    let what = if kept { "kept link" } else { "tab" };
    let its = if n == 1 { format!("its {what}") } else { format!("its {n} {what}s") };
    rows.push(if sp.private {
        // Private browsing has no shelf.
        let mut row = act(Action::LetGoFolder, format!("Closes {its}: private browsing keeps nothing"), "Close");
        row.title = "Close this folder for good".into();
        row.danger()
    } else {
        act(Action::LetGoFolder, format!("Leaves with {its} for the shelf, to restore whole"), "Let go")
    });
    filter_followups_limit(rows, filter, 40)
}

// ---- Settings & shortcuts follow-ups ------------------------------------------------------------

/// What a reset leaves alone.
const RESET_KEEPS: &str = "All but your extensions, shortcuts, Space colours and logins";

/// Why a value can't be used, for the bar: the setting by its title, where the CLI says its key.
pub fn plain_error(spec: &settings::SettingSpec, err: &str) -> String {
    let named = format!("“{}”", spec.title);
    let err = err.replace(&format!("'{}'", spec.key), &named);
    // A key of one plain word, such as `extensions`, is a word of the sentence too.
    if spec.key.contains(['.', '_']) { err.replace(spec.key, &named) } else { err }
}

/// What to type for `spec` in place of a value that can't be used, or `err` where only it can say.
pub fn what_fits(spec: &settings::SettingSpec, err: &str) -> String {
    match spec.kind {
        SettingKind::Bool => "Type on or off".into(),
        SettingKind::Enum(choices) => {
            let labels: Vec<&str> = choices.iter().map(|(_, label)| *label).collect();
            match labels.split_last() {
                Some((last, rest)) if !rest.is_empty() => format!("Type {} or {last}", rest.join(", ")),
                _ => format!("Type {}", labels.join("")),
            }
        }
        SettingKind::Minutes(_) => "Type minutes (90), hours (3 h), or never".into(),
        SettingKind::Count(_) => format!("Type how many, up to {}, or no limit", settings::MAX_AWAKE_CEILING),
        SettingKind::Days(_, zero) => format!("Type days (30), weeks (2 weeks), or {}", zero.to_lowercase()),
        SettingKind::NonEmptyText { .. } => "It can't be empty".into(),
        SettingKind::Suggest => "Type auto, off, or an https:// address with {}".into(),
        _ => plain_error(spec, err),
    }
}

/// Every key of a command, as they are drawn: "⌃⌘↓ / ⌃⇥". Empty when it has none.
fn all_keys(keymap: &Keymap, id: &str) -> String {
    keymap.chords(id).iter().map(|c| c.glyphs()).collect::<Vec<_>>().join(" / ")
}

/// Builds follow-up rows for `CommandScope::Settings`: every setting on offer grouped by section, plus Keyboard shortcuts and Reset settings to defaults.
/// No row says a setting's key, here or in the scopes below: typing the key finds it.
pub fn settings_followups(cfg: &Config, filter: &str) -> Vec<FollowupItem> {
    let mut rows: Vec<(String, FollowupItem)> = Vec::with_capacity(settings::SETTINGS.len() + 2);
    for spec in settings::offered() {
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
            SettingKind::Enum(_) | SettingKind::Minutes(_) | SettingKind::Count(_) | SettingKind::Days(..) => {
                ("Choose", FollowupTarget::EnterScope(CommandScope::SettingEdit(spec.key)))
            }
            _ => ("Edit", FollowupTarget::EnterScope(CommandScope::SettingEdit(spec.key))),
        };
        let search_blob = format!("{} {} {} {} {}", spec.title, spec.key, disp, spec.keywords, spec.description);
        let row = FollowupItem::command(spec.title, spec.description, action_label, target).value(disp);
        rows.push((search_blob, row.group(spec.section.group_label())));
    }
    let shortcuts = FollowupTarget::EnterScope(CommandScope::Shortcuts);
    rows.push((
        "keyboard shortcuts keys.toml rebind hotkeys keybindings".into(),
        FollowupItem::command("Keyboard shortcuts", "Rebind, unbind, or reset any shortcut", "Browse", shortcuts).group("SHORTCUTS"),
    ));
    let reset = FollowupTarget::EnterScope(CommandScope::ResetSettings);
    rows.push((
        "reset settings defaults restore factory".into(),
        FollowupItem::command("Reset settings to defaults", RESET_KEEPS, "Review", reset).group("RESET").danger(),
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
        let target = FollowupTarget::SetConfig { key: spec.key, raw: def_raw };
        Some(FollowupItem::command(format!("Reset {} to default", spec.title), format!("Currently {cur_disp}"), "Reset", target).group("ACTIONS"))
    };
    let set = |raw: String| FollowupTarget::SetConfig { key: spec.key, raw };
    match spec.kind {
        SettingKind::Bool => {
            let on = matches!(settings::value_of(cfg, spec), TomlValue::Bool(true));
            let mut rows = vec![
                choice_row("On", "", set("true".into()), on),
                choice_row("Off", "", set("false".into()), !on),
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
                    let subtitle = match (spec.key, *canon) {
                        ("pages.scheme", "system") => "Follows your Mac",
                        ("pages.scheme", "light") => "Lointain and websites, light",
                        ("pages.scheme", "dark") => "Lointain and websites, dark",
                        ("text_size", "large") => "15% larger",
                        ("text_size", "largest") => "30% larger",
                        _ => "",
                    };
                    choice_row(*label, subtitle, set(raw), active)
                })
                .collect();
            if let Some(reset) = default_reset_row() {
                rows.push(reset);
            }
            filter_followups(rows, q)
        }
        SettingKind::Count(choices) => {
            let current = match settings::value_of(cfg, spec) {
                TomlValue::Int(n) => n,
                _ => 0,
            };
            let row = |count: u32, title: String, custom: bool| {
                let active = count == current;
                let row = choice_row(title, "", set(count.to_string()), active);
                if !active && custom { row.badge("Custom") } else { row }
            };
            let mut rows: Vec<FollowupItem> = choices.iter().map(|(count, label)| row(*count, (*label).to_string(), false)).collect();
            if !choices.iter().any(|(c, _)| *c == current) {
                let at = choices.iter().position(|(c, _)| *c > current).unwrap_or(choices.len());
                rows.insert(at, row(current, settings::max_awake_label(current), true));
            }
            if let Some(reset) = default_reset_row() {
                rows.push(reset);
            }
            match settings::parse_max_awake(q) {
                Some(typed) if !q.is_empty() => {
                    let listed = rows.iter().position(|r| r.target == FollowupTarget::SetConfig { key: spec.key, raw: typed.to_string() } && r.group.is_none());
                    match listed {
                        Some(i) => vec![rows.remove(i)],
                        None => vec![row(typed, settings::max_awake_label(typed), true)],
                    }
                }
                _ => {
                    let narrowed = filter_followups(rows, q);
                    if narrowed.is_empty() {
                        let subtitle = what_fits(spec, "");
                        vec![FollowupItem::command(format!("Invalid value for {}", spec.title), subtitle, "Fix input", FollowupTarget::Prompt).badge("Invalid")]
                    } else {
                        narrowed
                    }
                }
            }
        }
        SettingKind::Days(choices, zero) => {
            let current = match settings::value_of(cfg, spec) {
                TomlValue::Int(n) => n,
                _ => 0,
            };
            let row = |days: u32, title: String, custom: bool| {
                let active = days == current;
                let row = choice_row(title, "", set(days.to_string()), active);
                if !active && custom { row.badge("Custom") } else { row }
            };
            let mut rows: Vec<FollowupItem> = choices.iter().map(|(days, label)| row(*days, (*label).to_string(), false)).collect();
            if !choices.iter().any(|(d, _)| *d == current) {
                // "Forever" is the longest, and last.
                let at = choices.iter().position(|(d, _)| *d > current || (*d == 0 && zero == "Forever")).unwrap_or(choices.len());
                rows.insert(at, row(current, settings::days_label(current, zero), true));
            }
            if let Some(reset) = default_reset_row() {
                rows.push(reset);
            }
            match settings::parse_days(q, zero) {
                Some(typed) if !q.is_empty() => {
                    let listed = rows.iter().position(|r| r.target == FollowupTarget::SetConfig { key: spec.key, raw: typed.to_string() } && r.group.is_none());
                    match listed {
                        Some(i) => vec![rows.remove(i)],
                        None => vec![row(typed, settings::days_label(typed, zero), true)],
                    }
                }
                _ => {
                    let narrowed = filter_followups(rows, q);
                    if narrowed.is_empty() {
                        let subtitle = what_fits(spec, "");
                        vec![FollowupItem::command(format!("Invalid value for {}", spec.title), subtitle, "Fix input", FollowupTarget::Prompt).badge("Invalid")]
                    } else {
                        narrowed
                    }
                }
            }
        }
        SettingKind::Minutes(choices) => {
            let current = match settings::value_of(cfg, spec) {
                TomlValue::Int(n) => n,
                _ => 0,
            };
            let row = |minutes: u32, title: String, custom: bool| {
                let active = minutes == current;
                let row = choice_row(title, "", set(minutes.to_string()), active);
                if !active && custom { row.badge("Custom") } else { row }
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
                        let subtitle = what_fits(spec, "");
                        vec![FollowupItem::command(format!("Invalid value for {}", spec.title), subtitle, "Fix input", FollowupTarget::Prompt).badge("Invalid")]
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
                    Ok(_) => {
                        rows.push(FollowupItem::command(format!("Use custom suggest URL “{q}”"), "", "Save", set(q.to_string())).badge("Custom").group("CUSTOM"))
                    }
                    Err(err) => {
                        let title = format!("Invalid value for {}", spec.title);
                        rows.push(FollowupItem::command(title, what_fits(spec, &err), "Keep typing", FollowupTarget::Prompt).badge("Invalid").group("CUSTOM"))
                    }
                }
            }
            let is_auto = current == TomlValue::Bool(true);
            let is_off = current == TomlValue::Bool(false);
            let presets = vec![
                choice_row("Auto (built-in for DuckDuckGo, Google, Kagi)", "", set("auto".into()), is_auto).group("MODES"),
                choice_row("Off", "", set("off".into()), is_off).group("MODES"),
            ];
            if q.is_empty() || matches!(q.to_ascii_lowercase().as_str(), "auto" | "true" | "on" | "off" | "false") {
                rows.extend(filter_followups(presets, q));
            } else {
                rows.extend(presets);
            }
            rows
        }
        SettingKind::StringList { item_noun, .. } => {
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
                    Ok(_) => {
                        let subtitle = format!("The list will have {}", candidate.len());
                        rows.push(FollowupItem::command(format!("Add {item_noun} “{q}”"), subtitle, "Add", set(json_list)).badge("Add").group("ADD NEW"))
                    }
                    Err(err) => {
                        rows.push(FollowupItem::command(format!("Cannot add “{q}”"), plain_error(spec, &err), "Fix input", FollowupTarget::Prompt).badge("Invalid").group("ADD NEW"))
                    }
                }
            }
            for (idx, item) in current.iter().enumerate() {
                let mut without = current.clone();
                without.remove(idx);
                let json_list = serde_json::to_string(&without).unwrap_or_default();
                let row = FollowupItem::command(format!("Remove “{item}”"), format!("From {}", spec.title), "Remove", set(json_list));
                rows.push(row.group("CURRENT ITEMS").danger());
            }
            if current.is_empty() && q.is_empty() {
                // The dock shows them all until one is chosen, so none chosen is not none shown.
                let (title, subtitle) = if spec.id == settings::SettingId::SidebarPinnedExtensions {
                    (format!("No {item_noun} chosen"), format!("Type an {item_noun}'s id to show only those you choose"))
                } else {
                    (format!("No {item_noun}s configured"), format!("Type an {item_noun}'s folder and press Enter to add it"))
                };
                rows.push(FollowupItem::command(title, subtitle, "Keep typing", FollowupTarget::Prompt));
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
                    Ok(_) => {
                        let subtitle = format!("Currently {cur_disp}");
                        rows.push(FollowupItem::command(format!("Set {} to “{q}”", spec.title), subtitle, "Save", set(q.to_string())).group("NEW VALUE"))
                    }
                    Err(err) => {
                        let title = format!("Invalid value for {}", spec.title);
                        rows.push(FollowupItem::command(title, plain_error(spec, &err), "Fix input", FollowupTarget::Prompt).badge("Invalid").group("NEW VALUE"))
                    }
                }
            } else if matches!(spec.kind, SettingKind::Text { .. } | SettingKind::EndpointUrl) {
                let subtitle = format!("Currently {cur_disp}");
                rows.push(FollowupItem::command(format!("Clear {}", spec.title), subtitle, "Clear", set(String::new())).group("ACTIONS"));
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
                    let action = if active { "Current" } else { "Use preset" };
                    let row = FollowupItem::command(p.name, p.url, action, FollowupTarget::SetSearchPreset { name: p.name, url: p.url });
                    rows.push(row.badge(if active { "Current" } else { "Preset" }).group("SEARCH PRESETS"));
                }
            }

            if let Some(reset) = default_reset_row() {
                rows.push(reset);
            }
            if rows.is_empty() {
                rows.push(FollowupItem::command(format!("Current: {cur_disp}"), spec.description, "Keep typing", FollowupTarget::Prompt));
            }
            rows
        }
    }
}

/// Builds follow-up rows for `CommandScope::Shortcuts`: every bindable command and its current chord.
pub fn shortcuts_followups(keymap: &Keymap, filter: &str) -> Vec<FollowupItem> {
    let mut rows: Vec<(String, FollowupItem)> = Vec::new();
    for (id, title) in settings::all_shortcut_commands() {
        let keys = all_keys(keymap, id);
        let chords_text: Vec<String> = keymap.chords(id).into_iter().map(|c| c.text()).collect();
        let none = if keys.is_empty() { "Unbound" } else { "" };
        let blob = format!("{title} {id} {keys}{none} {}", chords_text.join(" "));
        let target = FollowupTarget::EnterScope(CommandScope::ShortcutEdit(id));
        // Its keys are drawn as keys, so the row's own number is not read as one more of them.
        rows.push((blob, FollowupItem::command(title, none, "Rebind", target).value(keys).group("KEYBOARD SHORTCUTS")));
    }
    let reset = FollowupItem::command("Reset all shortcuts to defaults", "Every command goes back to its default keys", "Reset all", FollowupTarget::ResetAllShortcuts);
    rows.push(("reset all shortcuts defaults restore keys".into(), reset.group("RESET").danger()));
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
                    let title = format!("Replace {other_title} and bind {title} to {}", glyphs.join(" / "));
                    let target = FollowupTarget::SetShortcut { id, chords: Some(texts), replace: true };
                    let row = FollowupItem::command(title, format!("{cg} is currently used by {other_title}"), "Replace", target);
                    rows.push(row.badge("Conflict").group("NEW SHORTCUT").danger());
                } else {
                    let now = all_keys(keymap, id);
                    let subtitle = if now.is_empty() { "Currently unbound".to_string() } else { format!("Currently {now}") };
                    let target = FollowupTarget::SetShortcut { id, chords: Some(texts), replace: false };
                    rows.push(FollowupItem::command(format!("Bind {title} to {}", glyphs.join(" / ")), subtitle, "Save", target).group("NEW SHORTCUT"));
                }
            }
            Ok(_) => {}
            Err(err) => {
                let subtitle = format!("{err} (example: cmd+b, ctrl+shift+k, f5)");
                let row = FollowupItem::command(format!("Invalid chord “{q}”"), subtitle, "Keep typing", FollowupTarget::Prompt);
                rows.push(row.badge("Invalid").group("NEW SHORTCUT"));
            }
        }
    }
    let current = all_keys(keymap, id);
    if q.is_empty() || "unbind".starts_with(&q.to_ascii_lowercase()) || "clear".starts_with(&q.to_ascii_lowercase()) {
        let subtitle = if current.is_empty() { "Already unbound".into() } else { format!("Clears {current}") };
        let target = FollowupTarget::SetShortcut { id, chords: Some(vec![]), replace: false };
        rows.push(FollowupItem::command(format!("Unbind {title}"), subtitle, "Unbind", target).group("ACTIONS"));
    }
    if q.is_empty() || "reset".starts_with(&q.to_ascii_lowercase()) {
        let defaults = Keymap::default().chords(id);
        let reset_conflicts: Vec<(String, &str)> = defaults
            .iter()
            .filter_map(|c| keymap.lookup(c).filter(|other| *other != id).map(|other| (c.glyphs(), other)))
            .collect();
        if let Some((cg, other)) = reset_conflicts.first() {
            let other_title = settings::shortcut_title(other);
            let (row_title, subtitle) = if reset_conflicts.len() == 1 {
                (
                    format!("Replace {other_title} and reset {title} to default"),
                    format!("{cg} is currently used by {other_title}"),
                )
            } else {
                let parts: Vec<String> = reset_conflicts
                    .iter()
                    .map(|(g, o)| format!("{g} ({})", settings::shortcut_title(o)))
                    .collect();
                (
                    format!("Replace conflicting shortcuts and reset {title} to default"),
                    format!("{} are currently in use", parts.join(", ")),
                )
            };
            let target = FollowupTarget::SetShortcut { id, chords: None, replace: true };
            let row = FollowupItem::command(row_title, subtitle, "Replace", target);
            rows.push(row.badge("Conflict").group("ACTIONS").danger());
        } else {
            let target = FollowupTarget::SetShortcut { id, chords: None, replace: false };
            let keys = all_keys(&Keymap::default(), id);
            let back_to = if keys.is_empty() { "Back to no keys".to_string() } else { format!("Back to {keys}") };
            rows.push(FollowupItem::command(format!("Reset {title} to default"), back_to, "Reset", target).group("ACTIONS"));
        }
    }
    rows
}

/// Builds confirmation rows for `CommandScope::ResetSettings`.
/// Safety invariant: Cancel is always present, and typing anything other than `""` or `"reset"`
/// puts Cancel on row 0 so pressing Enter never resets accidentally.
pub fn reset_settings_followups(filter: &str) -> Vec<FollowupItem> {
    let reset_row = FollowupItem::command("Reset all settings to defaults", RESET_KEEPS, "Reset", FollowupTarget::ConfirmResetSettings).danger();
    let cancel = back_row("Cancel", "Keep your current settings");
    let q = filter.trim();
    confirm_rows(q.is_empty() || q.eq_ignore_ascii_case("reset"), reset_row, cancel)
}

// ---- Ranking & filtering follow-ups -------------------------------------------------------------

fn filter_followups_with_blob(rows: Vec<(String, FollowupItem)>, filter: &str, limit: usize) -> Vec<FollowupItem> {
    rank_followups(rows, filter, limit, |q, (blob, _)| commands::score(q, blob).map(|(s, _)| s), |(_, it)| it)
}

/// The shared filter: with a blank `filter`, the first `limit` rows in order; otherwise the rows
/// `score` matches (given the trimmed query), best first and ties in list order, at most `limit`,
/// each made into its row by `into_item`.
pub(crate) fn rank_followups<T>(
    rows: Vec<T>,
    filter: &str,
    limit: usize,
    score: impl Fn(&str, &T) -> Option<i64>,
    into_item: impl Fn(T) -> FollowupItem,
) -> Vec<FollowupItem> {
    let q = filter.trim();
    if q.is_empty() {
        return rows.into_iter().take(limit).map(into_item).collect();
    }
    let mut scored: Vec<(i64, usize, T)> = rows
        .into_iter()
        .enumerate()
        .filter_map(|(idx, row)| Some((score(q, &row)?, idx, row)))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(limit).map(|(_, _, row)| into_item(row)).collect()
}

/// Filters `rows` by `filter` using the command bar's own scorer, preserving order on ties.
pub fn filter_followups(rows: Vec<FollowupItem>, filter: &str) -> Vec<FollowupItem> {
    filter_followups_limit(rows, filter, 12)
}

fn filter_followups_limit(rows: Vec<FollowupItem>, filter: &str, limit: usize) -> Vec<FollowupItem> {
    rank_followups(
        rows,
        filter,
        limit,
        |q, it| {
            let text = format!("{} {} {}", it.title, it.subtitle, it.badge.unwrap_or(""));
            commands::score(q, &text).map(|(s, _)| s)
        },
        |it| it,
    )
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{Sources, rank};
    use crate::model::ArchiveId;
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
            now: 0,
            picks: &[],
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
        assert_eq!(visual_mode(Some(&BarScope::Command(CommandScope::EndPrivate)), None, "", 0), VisualMode::Danger);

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
    fn end_private_keeps_cancel_and_never_targets_a_normal_space() {
        let mut b = sample_browser();
        b.open_private("Private");
        let empty = end_private_followups(&b, "");
        assert_eq!(empty[0].target, FollowupTarget::ConfirmEndPrivate);
        assert_eq!(empty[1].target, FollowupTarget::Cancel);
        for typed in ["no", "del", "cancel", "stop", "xyz"] {
            let rows = end_private_followups(&b, typed);
            assert!(rows.iter().any(|r| r.target == FollowupTarget::Cancel), "Cancel missing for {typed:?}");
            assert_eq!(rows[0].target, FollowupTarget::Cancel, "typing {typed:?} must put Cancel on row 0, not Delete");
        }

        for confirm in ["end", "Private"] {
            let rows = end_private_followups(&b, confirm);
            assert_eq!(rows[0].target, FollowupTarget::ConfirmEndPrivate);
            assert_eq!(rows[1].target, FollowupTarget::Cancel);
        }

        let solo = Browser::new("Personal");
        let del_solo = end_private_followups(&solo, "delete");
        assert!(del_solo.iter().all(|r| r.target != FollowupTarget::ConfirmEndPrivate));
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

        // Settings scope lists every setting on offer + Shortcuts + Reset, and no hidden one.
        let rows = settings_followups(&cfg, "");
        assert_eq!(rows.len(), settings::offered().count() + 2);
        for spec in settings::SETTINGS {
            let listed = rows.iter().any(|r| r.title == spec.title);
            assert_eq!(listed, spec.section.offered(), "{} in the Settings scope", spec.key);
        }
        for q in ["ai.provider", "ollama", "chatgpt"] {
            let found = settings_followups(&cfg, q);
            assert!(!found.iter().any(|r| r.title.starts_with("AI ")), "{q} finds a hidden setting: {found:?}");
        }

        // Filtering by canonical dot-key finds the exact setting.
        let filtered = settings_followups(&cfg, "downloads.preview_pdfs");
        assert_eq!(filtered[0].title, "Open saved PDFs in Lointain");
        assert_eq!(
            filtered[0].target,
            FollowupTarget::SetConfig { key: "downloads.preview_pdfs", raw: "false".into() }
        );

        // So does the key of any other, though no row says a key, in the list or in a setting's own
        // scope, whatever is typed there and whatever is set.
        let mut filled = cfg.clone();
        filled.extensions = vec!["one".into(), "two".into()];
        filled.sidebar.pinned_extensions = vec!["one".into(), "two".into()];
        for spec in settings::offered() {
            let found = settings_followups(&cfg, spec.key);
            let at = found.iter().position(|r| r.title == spec.title).unwrap_or_else(|| panic!("typing {}", spec.key));
            // A key of one plain word (`extensions`) finds whatever says that word too.
            assert!(at == 0 || !spec.key.contains(['.', '_']), "typing {} finds {} first", spec.key, found[0].title);
            assert_eq!(found[at].value.as_deref(), Some(&*settings::display_value(&cfg, spec)));
            assert!(spec.description.chars().count() <= 76, "{} is cut off in the bar", spec.key);
            let typed = ["", "on", "zzz", "0", "https://a.example/?q={}", "~nobody/x", "nngceckbapebfimnlniiiahkandclblb"];
            let own = [&cfg, &filled].into_iter().flat_map(|c| typed.into_iter().flat_map(|q| setting_edit_followups(c, spec.key, q)));
            // `set <key> <value>` in the bar says why a value can't be used, for any kind of setting.
            let why = settings::parse_value(spec, "zzz").err().map(|err| plain_error(spec, &err));
            let says = own.chain(rows.clone()).map(|row| format!("{} | {} | {}", row.title, row.subtitle, row.value.unwrap_or_default())).chain(why);
            for words in says {
                // A key of one plain word is also a word: said as a key, it is in quotes or alone after "From".
                let named = if spec.key.contains(['.', '_']) { words.contains(spec.key) } else { words.contains(&format!("'{}'", spec.key)) || words.contains(&format!("From {}", spec.key)) };
                assert!(!named, "{} is on screen: {words}", spec.key);
            }
        }
        for (id, title) in settings::all_shortcut_commands() {
            let found = shortcuts_followups(&km, id);
            assert!(found.iter().any(|r| r.title == title), "typing {id}");
            for row in ["", "cmd+shift+y"].into_iter().flat_map(|q| shortcut_edit_followups(&km, id, q)).chain(found) {
                assert!(!format!("{} | {}", row.title, row.subtitle).contains(id), "{id} is on screen");
            }
        }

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
        assert_eq!(listed[0].value.as_deref(), Some("2 h"));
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

    // ---- Follow-up rows snapshot ----------------------------------------------------------------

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
        // A folder archived on its own, waiting in the folder archive.
        let trip = b.new_tab(sp, "https://trip.example").unwrap();
        let tf = b.create_folder(sp, "Trip", Section::Regular, &[trip]).unwrap();
        b.archive_folder(sp, tf, 9).unwrap();
        b.select_tab(docs).unwrap();
        b
    }

    /// Every follow-up row as one line: kind, title, subtitle, action, target, badge, group, danger.
    fn render_rows(out: &mut String, call: &str, rows: &[FollowupItem]) {
        use std::fmt::Write;
        let mut seen = std::collections::BTreeSet::new();
        for r in rows {
            let key = format!("{:?}|{}|{:?}", r.kind, r.title, r.target);
            assert!(seen.insert(key.clone()), "duplicate follow-up row in `{call}`: {key}");
        }
        let _ = writeln!(out, "## {call}");
        for r in rows {
            let _ = writeln!(
                out,
                "{:?} | {} | {} | {} | {:?} | {:?} | {:?} | {}",
                r.kind, r.title, r.subtitle, r.action_label, r.target, r.badge, r.group, r.danger
            );
            if let Some(value) = &r.value {
                let _ = writeln!(out, "    = {value}");
            }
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
                render_rows(o, &format!("end_private {bn} {q:?}"), &end_private_followups(br, q));
            }
            for q in filters {
                render_rows(o, &format!("split_with {bn} {q:?}"), &split_with_followups(br, q));
                render_rows(o, &format!("move_tab {bn} {q:?}"), &move_tab_followups(br, q));
                render_rows(o, &format!("spaces {bn} {q:?}"), &space_followups(br, q));
                for &sid in &normal {
                    render_rows(o, &format!("space_scope {bn} {sid:?} {q:?}"), &space_scope_followups(br, sid, q));
                }
            }
            for q in ["", "old", "trip.example", "zzz"] {
                let text = |id: ShelfId| (id == ShelfId::Folder(ArchiveId(0))).then_some("Text kept for now");
                render_rows(o, &format!("shelf {bn} {q:?}"), &crate::shelf::rows(br, &[], &text, 3_600, q));
            }
            let folders: Vec<FolderId> = br.current().folders.iter().map(|f| f.id).chain([FolderId(999)]).collect();
            for fid in folders {
                for q in ["", "kept", "split", "zzz"] {
                    render_rows(o, &format!("folder_scope {bn} {fid:?} {q:?}"), &folder_scope_followups(br, fid, q));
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
                SettingKind::Count(_) => "6".into(),
                SettingKind::Days(..) => "14".into(),
                SettingKind::Suggest => "off".into(),
                SettingKind::StringList { .. } => "[\"one\",\"two\",\"three\"]".into(),
                SettingKind::SearchUrl => "https://kagi.com/search?q={}".into(),
                SettingKind::EndpointUrl => "https://api.example/v1".into(),
                SettingKind::DownloadsFolder => continue,
                SettingKind::Text { .. } | SettingKind::NonEmptyText { .. } => "Custom".into(),
            };
            if let Ok(val) = settings::parse_value(spec, &raw) {
                let _ = crate::settings_events::reduce(&mut changed, crate::settings_events::SettingChange::Set { key: spec.key, value: val });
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
            let src = Sources { browser: &b, history: &[], now: 0, picks: &[], mods: &[], search_template: etpl, search_name: ename, preview_pdfs: true };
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
                    BarScope::SearchQuery { .. } | BarScope::Space(_) | BarScope::Folder(_) => prop_assert!(false),
                }
            }

            // A private confirmation always offers cancellation.
            let mut session = b.clone();
            session.open_private("Private");
            let del_rows = end_private_followups(&session, &filter);
            prop_assert!(del_rows.iter().any(|r| r.target == FollowupTarget::Cancel));
            let ft = filter.trim();
            if !ft.is_empty() && !ft.eq_ignore_ascii_case("end") && !ft.eq_ignore_ascii_case("Private") {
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
